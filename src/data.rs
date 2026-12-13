use anyhow::Result;
use chrono::{DateTime, Duration as Span, Local, TimeZone};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value as V;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    Storage::FileSystem::*,
    System::Threading::WaitForSingleObject,
};
struct FolderWatch(HANDLE, i64);
impl FolderWatch {
    fn start(path: &Path) -> Self {
        let w: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        Self(
            unsafe {
                FindFirstChangeNotificationW(
                    w.as_ptr(),
                    1,
                    FILE_NOTIFY_CHANGE_DIR_NAME
                        | FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_LAST_WRITE
                        | FILE_NOTIFY_CHANGE_SIZE,
                )
            },
            0,
        )
    }
    fn changed(&mut self) -> bool {
        unsafe {
            if self.0 == INVALID_HANDLE_VALUE {
                return true;
            }
            if WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT {
                return now() - self.1 >= 90;
            }
            if FindNextChangeNotification(self.0) == 0 {
                FindCloseChangeNotification(self.0);
                self.0 = INVALID_HANDLE_VALUE
            }
            true
        }
    }
}
impl Drop for FolderWatch {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                FindCloseChangeNotification(self.0);
            }
        }
    }
}
use std::{
    collections::{BTreeMap, HashMap as Map, HashSet as Set},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};
pub const N: usize = 10;
pub const NAMES: [&str; N + 1] = [
    "Codex",
    "可可 · ACP",
    "Antigravity",
    "DeepSeek Harness",
    "Claude Code",
    "OpenCode",
    "Gemini CLI",
    "Cline",
    "LM Studio",
    "ZCode",
    "Antigravity ACP",
];
pub const SOURCES: [&str; N + 1] = [
    "原生 · 会话日志",
    "ACP · 模型步骤",
    "原生 / CC 会话补缺",
    "原生 · 会话日志",
    "原生 · 项目日志",
    "原生 · 消息库",
    "原生 · 会话文件",
    "原生 · 任务记录",
    "原生 · 对话记录",
    "CC Switch · 汇总",
    "ACP · 模型步骤",
];
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn cutoff() -> i64 {
    thread_local! {static LIMIT: std::cell::Cell<(i64,i64)>=const{std::cell::Cell::new((0,0))};}
    LIMIT.with(|l| {
        let (until, limit) = l.get();
        let t = now();
        if t < until {
            return limit;
        }
        let n = start(7);
        l.set(((t + 1).min(start(0)), n));
        n
    })
}
pub fn start(days: i64) -> i64 {
    let d = Local::now().date_naive() - Span::days(days - 1);
    Local
        .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .timestamp()
}
pub fn date(t: i64, fmt: &str) -> String {
    if t == 0 {
        return "—".into();
    }
    Local
        .timestamp_opt(t, 0)
        .single()
        .map(|d| d.format(fmt).to_string())
        .unwrap_or_default()
}
fn ts(v: &V) -> i64 {
    if let Some(n) = v.as_i64() {
        return if n > 100000000000 { n / 1000 } else { n };
    }
    DateTime::parse_from_rfc3339(st(v))
        .map(|d| d.timestamp())
        .unwrap_or_default()
}
fn st(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn n(v: &V) -> u64 {
    v.as_u64().unwrap_or(0)
}
fn uid(s: &str) -> u64 {
    s.bytes().fold(14695981039346656037u64, |a, x| {
        (a ^ x as u64).wrapping_mul(1099511628211)
    })
}
fn model(v: &V) -> String {
    if v.is_object() {
        return model(&v["model"]);
    }
    let s = st(v);
    if s.is_empty() || s.len() > 120 || s.chars().any(|c| c.is_control() || c == '\\') {
        return "未标明模型".into();
    }
    s.into()
}
pub fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").unwrap().into()
}
pub fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").unwrap().into()
}
pub fn state_dir() -> PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!("TokenPulse-tests-{}", std::process::id()))
    }
    #[cfg(not(test))]
    local().join("TokenPulse")
}
pub fn store<T: Serialize>(name: &str, obj: &T) -> Result<()> {
    let p = state_dir();
    fs::create_dir_all(&p)?;
    let temp = p.join(format!("{name}.{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_vec(obj)?)?;
    fs::rename(temp, p.join(name))?;
    Ok(())
}
pub fn read<T: for<'a> Deserialize<'a> + Default>(name: &str) -> T {
    fs::read(state_dir().join(name))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn db(p: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(
        p,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    c.busy_timeout(Duration::from_millis(18))?;
    c.execute_batch("PRAGMA query_only=ON;PRAGMA trusted_schema=OFF;PRAGMA cache_size=-512;")?;
    Ok(c)
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub fresh: u64,
    pub read: u64,
    pub out: u64,
    pub think: u64,
    pub writes: u64,
}
impl Usage {
    pub fn total(&self, cached: bool) -> u64 {
        self.fresh + self.out + if cached { self.read } else { 0 }
    }
    fn add(&mut self, o: Usage) {
        self.fresh += o.fresh;
        self.read += o.read;
        self.out += o.out;
        self.think += o.think;
        self.writes += o.writes
    }
    pub fn rate(&self) -> String {
        let t = self.fresh + self.read;
        if t == 0 {
            "—".into()
        } else {
            format!("{:.1}%", self.read as f64 * 100. / t as f64)
        }
    }
}
fn usage(fresh: u64, read: u64, out: u64, think: u64, writes: u64) -> Usage {
    Usage {
        fresh,
        read,
        out,
        think,
        writes,
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Item {
    at: i64,
    u: Usage,
    model: String,
    aux: bool,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Ledger {
    data: [Map<u64, Item>; N],
    pub bridge_ids: Set<u64>,
    pub born: i64,
    #[serde(default)]
    ag_owner: Map<u64, u64>,
    #[serde(default)]
    other_acp: Set<u64>,
    #[serde(skip)]
    ag_changed: bool,
    #[serde(skip)]
    main_changed: bool,
}
impl Ledger {
    fn put(&mut self, i: usize, key: &str, at: i64, u: Usage, m: String, aux: bool) {
        if at < cutoff() || at > now() + 300 || u.total(true) == 0 {
            return;
        }
        let key = uid(key);
        let next = Item {
            at,
            u,
            model: m,
            aux,
        };
        if self.data[i].get(&key) == Some(&next) {
            return;
        }
        self.data[i].insert(key, next);
        if i == 2 {
            self.ag_changed = true
        } else {
            self.main_changed = true
        }
    }
}
#[derive(Default, Clone, Serialize, Debug, PartialEq)]
pub struct Sum {
    pub u: Usage,
    pub last: i64,
    pub first: i64,
    pub count: usize,
    pub aux: Usage,
    pub checks: usize,
    pub models: BTreeMap<String, Usage>,
    pub days: BTreeMap<String, Usage>,
    pub estimate: Option<f64>,
}
#[derive(Deserialize)]
struct Rate {
    input: f64,
    read: f64,
    output: f64,
    write: f64,
}
fn estimate(i: usize, s: &Sum, prices: &Map<String, Rate>) -> Option<f64> {
    if s.models.is_empty() {
        return None;
    }
    let mut value = 0.;
    for (m, u) in &s.models {
        let r = prices
            .get(&format!("{}|{}", NAMES[i], m))
            .or_else(|| prices.get(m))?;
        value += u.fresh.saturating_sub(u.writes) as f64 * r.input
            + u.writes as f64 * r.write
            + u.read as f64 * r.read
            + u.out as f64 * r.output;
    }
    if value.is_finite() && value >= 0. {
        Some(value / 1e6)
    } else {
        None
    }
}
#[derive(Default, Clone, Serialize, Debug, PartialEq)]
pub struct Audit {
    pub excluded: usize,
    pub unknown: usize,
    pub matched: usize,
    pub fallback: usize,
    pub no_usage: usize,
    pub dsh_bridge: usize,
    pub retained: i64,
    pub coverage: usize,
    pub acp_fallback: usize,
}
#[derive(Default, Clone, Serialize, Debug, PartialEq)]
pub struct View {
    pub period: [[Sum; N + 1]; 2],
    pub status: [String; N + 1],
    pub has_bridge: bool,
    pub bridge: [Sum; 2],
    pub audit: Audit,
    pub last_sync: i64,
    pub born: i64,
    pub saved: bool,
}
impl View {
    pub fn tools(&self) -> Vec<usize> {
        (0..=N)
            .filter(|i| match *i {
                1 => self.has_bridge,
                N => self.period[1][N].count > 0,
                _ => true,
            })
            .collect()
    }
    pub fn total(&self, week: usize) -> Usage {
        let mut u = Usage::default();
        for s in &self.period[week] {
            u.add(s.u)
        }
        u
    }
    pub fn order(&self, week: usize, cache: bool) -> Vec<usize> {
        let mut a = self.tools();
        a.sort_by_key(|i| std::cmp::Reverse(self.period[week][*i].u.total(cache)));
        a
    }
    pub fn stale(&self) -> bool {
        self.status.iter().any(|s| s.contains("重试")) || !self.saved
    }
}
#[derive(Default)]
struct Cursor {
    size: u64,
    stamp: u128,
    model: String,
    sid: String,
    last: u64,
    modern: bool,
    tail: Vec<u8>,
    skip: bool,
}
pub struct Engine {
    watchers: Map<PathBuf, FolderWatch>,
    ledger: Ledger,
    cur: Map<PathBuf, Cursor>,
    status: [String; N + 1],
    audit: Audit,
    home: PathBuf,
    local: PathBuf,
    stamps: Map<String, u64>,
    last_day: i64,
    dirty: bool,
    rev: u64,
    seen: [bool; N],
    pub saved: bool,
    ag_cache: Vec<(PathBuf, String)>,
    ag_valid: Set<String>,
    ag_skip: Set<String>,
    ag_primary: Set<String>,
    last_index: i64,
    ag_recent: Map<PathBuf, String>,
    ag_times: Map<String, String>,
    last_snapshot: i64,
}
fn fstamp(p: &Path) -> u128 {
    p.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or_default()
}
fn sign(p: &Path) -> u64 {
    (fstamp(p) as u64).wrapping_add(fstamp(&PathBuf::from(format!("{}-wal", p.display()))) as u64)
}
fn marker(s: &str) -> bool {
    let s = s
        .to_ascii_lowercase()
        .replace("%2d", "-")
        .replace("%5c", "/")
        .replace("%2f", "/")
        .replace('\\', "/");
    s.contains("cocoabot-acp-")
        || s.contains("cocoabotbridge")
        || s.contains("/cocoabot/")
        || s.contains("/cocoabot\"")
        || s.contains("cocoabot-bridge")
        || s.contains("cocoabot--")
        || s.contains("cocoabot-data-dsh-workdir")
}
fn is_bridge(p: &Path) -> bool {
    marker(&p.to_string_lossy())
        || p.components()
            .any(|v| v.as_os_str().to_string_lossy().starts_with("cocoabot-"))
}
impl Engine {
    pub fn new() -> Self {
        let mut ledger: Ledger = read("usage-v1.json");
        if ledger.data[2].is_empty() {
            let prior: Ledger = read("steps-v1.json");
            ledger.data[2] = prior.data.into_iter().nth(2).unwrap_or_default();
            ledger.ag_owner = prior.ag_owner;
            ledger.bridge_ids = prior.bridge_ids;
            ledger.other_acp = prior.other_acp;
        }
        let legacy: Vec<u64> = read("legacy-bridge-hashes.json");
        ledger.bridge_ids.extend(legacy);
        if ledger.born == 0 {
            ledger.born = now()
        }
        Self {
            ledger,
            watchers: Map::new(),
            cur: Map::new(),
            status: Default::default(),
            audit: Audit::default(),
            home: home(),
            local: local(),
            stamps: Map::new(),
            last_day: 0,
            dirty: true,
            rev: 0,
            seen: [false; N],
            saved: true,
            ag_cache: vec![],
            ag_valid: Set::new(),
            ag_skip: Set::new(),
            ag_primary: Set::new(),
            last_index: 0,
            ag_recent: Map::new(),
            ag_times: Map::new(),
            last_snapshot: 0,
        }
    }
    pub fn view(&self) -> View {
        let mut v = View {
            audit: self.audit.clone(),
            status: self.status.clone(),
            last_sync: now(),
            born: self.ledger.born,
            saved: self.saved,
            has_bridge: self.seen[1],
            ..Default::default()
        };
        let cut = [start(1), start(7)];
        let labels: Vec<_> = (1..=7)
            .map(|k| (start(k), date(start(k), "%m-%d")))
            .collect();
        let current = now();
        for (src, items) in self.ledger.data.iter().enumerate() {
            for (key, e) in items {
                if e.at > current + 60 {
                    continue;
                }
                // A Bridge flow is a turn summary. Only native ACP steps (or their
                // keyed CC mirror) are billable in the cross-tool view.
                let mut i = src;
                if src == 2 {
                    let Some(owner) = self.ledger.ag_owner.get(key) else {
                        continue;
                    };
                    if self.ledger.bridge_ids.contains(owner) {
                        i = if v.has_bridge { 1 } else { N }
                    } else if self.ledger.other_acp.contains(owner) {
                        i = N
                    }
                }
                let Some((_, day)) = labels.iter().find(|(at, _)| e.at >= *at) else {
                    continue;
                };
                for p in 0..2 {
                    if e.at < cut[p] {
                        continue;
                    }
                    let a = if src == 1 {
                        &mut v.bridge[p]
                    } else {
                        &mut v.period[p][i]
                    };
                    a.u.add(e.u);
                    a.last = a.last.max(e.at);
                    if a.first == 0 || a.first > e.at {
                        a.first = e.at
                    };
                    a.count += 1;
                    if e.aux {
                        a.aux.add(e.u);
                        a.checks += 1
                    }
                    a.models.entry(e.model.clone()).or_default().add(e.u);
                    a.days.entry(day.clone()).or_default().add(e.u);
                }
            }
        }
        v.status[N] = v.status[2].clone();
        if v.has_bridge && v.status[2].contains("重试") {
            v.status[1] = v.status[2].clone()
        }
        let prices: Map<String, Rate> = read("prices.json");
        for period in &mut v.period {
            for (i, s) in period.iter_mut().enumerate() {
                s.estimate = estimate(i, s, &prices)
            }
        }
        v
    }
    fn changed(&mut self) {
        self.rev += 1;
        self.dirty = true
    }
    pub fn scan(&mut self) -> Option<View> {
        self.refresh(true)
    }
    pub fn cached(&mut self) -> Option<View> {
        if self.ledger.data.iter().all(Map::is_empty) {
            return None;
        }
        self.seen[1] = self
            .local
            .join("CocoaBotBridge/accounts")
            .read_dir()
            .is_ok_and(|r| r.flatten().any(|f| f.path().join("cocoa.sqlite").is_file()));
        self.status.fill("正在核对".to_string());
        Some(self.view())
    }
    // Checkpoint large step history separately. Native transcripts are authoritative.
    fn checkpoint(&mut self) -> bool {
        let l = &mut self.ledger;
        let mut steps = Ledger::default();
        std::mem::swap(&mut steps.data[2], &mut l.data[2]);
        std::mem::swap(&mut steps.ag_owner, &mut l.ag_owner);
        std::mem::swap(&mut steps.bridge_ids, &mut l.bridge_ids);
        std::mem::swap(&mut steps.other_acp, &mut l.other_acp);
        if self.last_snapshot == 0 || (l.ag_changed && now() - self.last_snapshot >= 90) {
            if store("steps-v1.json", &steps).is_ok() {
                l.ag_changed = false;
                self.last_snapshot = now();
            } else {
                l.ag_changed = true;
                self.last_snapshot = 0;
            }
        }
        if self.last_snapshot != 0 && l.main_changed && store("usage-v1.json", l).is_ok() {
            l.main_changed = false;
        }
        std::mem::swap(&mut steps.data[2], &mut l.data[2]);
        std::mem::swap(&mut steps.ag_owner, &mut l.ag_owner);
        std::mem::swap(&mut steps.bridge_ids, &mut l.bridge_ids);
        std::mem::swap(&mut steps.other_acp, &mut l.other_acp);
        self.last_snapshot != 0 && !l.main_changed
    }
    pub fn refresh(&mut self, persist: bool) -> Option<View> {
        let rev = self.rev;
        let old = self.status.clone();
        let day = start(1);
        if day != self.last_day {
            self.last_snapshot = 0;
            self.ledger.main_changed = true;
            self.last_day = day;
            self.stamps.clear();
            let cut = start(7);
            for m in &mut self.ledger.data {
                m.retain(|_, e| e.at >= cut)
            }
            self.changed()
        }
        self.seen = [false; N];
        for i in [1, 0, 2, 3, 4, 5, 6, 7, 8, 9] {
            let timer = std::time::Instant::now();
            let r = match i {
                1 => self.bridge(),
                2 => self.ag(),
                5 => self.open_code(),
                9 => self.cc(),
                _ => self.files(i),
            };
            if cfg!(debug_assertions) {
                eprintln!("{} {:?}", NAMES[i], timer.elapsed())
            }
            self.status[i] = match r {
                Err(_) => "暂不可读 · 下轮重试",
                Ok(()) if self.seen[i] => "已检测",
                _ => "未发现",
            }
            .to_owned()
        }
        if self.ledger.ag_changed && now() - self.last_snapshot >= 90 {
            self.dirty = true
        }
        if rev == self.rev && old == self.status && !self.dirty {
            return None;
        }
        if self.dirty && persist {
            self.saved = self.checkpoint();
            self.dirty = !self.saved
        }
        Some(self.view())
    }
    fn bridge(&mut self) -> Result<()> {
        let base = self.local.join("CocoaBotBridge/accounts");
        if !base.exists() {
            return Ok(());
        }
        let mut files = vec![];
        let mut sig = 0u64;
        for x in fs::read_dir(base)?.flatten() {
            let p = x.path().join("cocoa.sqlite");
            if p.is_file() {
                sig = sig.wrapping_add(sign(&p));
                files.push(p)
            }
        }
        if files.is_empty() {
            return Ok(());
        }
        self.seen[1] = true;
        if self.stamps.get("bridge") == Some(&sig) {
            return Ok(());
        }
        let mut missing = 0;
        let mut min = 0;
        for p in files {
            let d = db(&p)?;
            let acc = uid(&p.to_string_lossy());
            let mut requests = Map::new();
            let mut rows = vec![];
            let mut q =
                d.prepare("SELECT seq,channel,at,event FROM flows WHERE at>=?1 ORDER BY seq")?;
            let mut it = q.query([start(7) * 1000])?;
            while let Some(r) = it.next()? {
                let seq: i64 = r.get(0)?;
                let channel = String::from_utf8_lossy(r.get_ref(1)?.as_bytes().unwrap_or_default())
                    .into_owned();
                let at = r.get::<_, i64>(2)? / 1000;
                if min == 0 || min > at {
                    min = at
                }
                let raw = r.get_ref(3)?.as_bytes()?;
                if !std::str::from_utf8(raw).is_ok_and(|s| {
                    s.contains("model-usage")
                        || s.contains("model-request")
                        || s.contains("ambient-precheck")
                }) {
                    continue;
                }
                let Ok(j) = serde_json::from_slice::<V>(raw) else {
                    continue;
                };
                let stage = st(&j["stage"]);
                let id = format!("{}:{}", channel, j["id"]);
                if stage == "model-request" {
                    requests.insert(id, model(&j["model"]));
                    continue;
                }
                if !matches!(stage, "model-usage" | "ambient-precheck") {
                    continue;
                }
                let Some(u) = bridge_usage(&j) else {
                    missing += 1;
                    continue;
                };
                rows.push((
                    seq,
                    at,
                    id,
                    u,
                    stage == "ambient-precheck",
                    model(&j["model"]),
                ));
            }
            drop(it);
            drop(q);
            drop(d);
            for (seq, at, id, u, aux, m) in rows {
                let m = if aux && m == "未标明模型" {
                    "辅助预检 · 模型未报".into()
                } else if !aux {
                    requests.get(&id).cloned().unwrap_or(m)
                } else {
                    m
                };
                if m == "未标明模型"
                    && self.ledger.data[1].contains_key(&uid(&format!("{acc}:{seq}:{at}")))
                {
                    continue;
                }
                self.ledger
                    .put(1, &format!("{acc}:{seq}:{at}"), at, u, m, aux);
            }
        }
        self.audit.no_usage = missing;
        self.audit.retained = min;
        self.stamps.insert("bridge".into(), sig);
        self.changed();
        Ok(())
    }
    fn open_code(&mut self) -> Result<()> {
        let p = self.home.join(".local/share/opencode/opencode.db");
        if !p.is_file() {
            return Ok(());
        }
        self.seen[5] = true;
        let sig = sign(&p);
        if self.stamps.get("op") == Some(&sig) {
            return Ok(());
        }
        let d = db(&p)?;
        let mut q = d.prepare("SELECT id,time_created,data FROM message WHERE time_created>=?1")?;
        let mut a = q.query([start(7) * 1000])?;
        while let Some(r) = a.next()? {
            let j: V = serde_json::from_str(r.get_ref(2)?.as_str()?)?;
            if j["role"] != "assistant" {
                continue;
            }
            let u = &j["tokens"];
            let w = n(&u["cache"]["write"]);
            let read = n(&u["cache"]["read"]);
            let f = n(&u["input"]) + w;
            let out = n(&u["output"]);
            let think = n(&u["reasoning"]);
            let o = if n(&u["total"]) == f + read + out {
                out
            } else {
                out + think
            };
            self.ledger.put(
                5,
                r.get_ref(0)?.as_str()?,
                r.get::<_, i64>(1)? / 1000,
                usage(f, read, o, think, w),
                model(&j["modelID"]),
                false,
            );
        }
        self.stamps.insert("op".into(), sig);
        self.changed();
        Ok(())
    }

    fn ag(&mut self) -> Result<()> {
        let root = self.home.join(".gemini");
        let paths = ["antigravity-cli", "antigravity", "antigravity-ide"].map(|n| root.join(n));
        let recent_cut = (chrono::Utc::now() - Span::minutes(5))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        let sig = paths.iter().fold(0u64, |a, p| {
            a.wrapping_add(sign(&p.join("conversation_summaries.db")))
        });
        self.seen[2] = paths
            .iter()
            .any(|p| p.join("conversation_summaries.db").exists());
        if self.stamps.get("ag") != Some(&sig) || now() - self.last_index > 120 {
            let mut pending = Vec::new();
            let mut cocoa = Set::new();
            let mut protocol = Set::new();
            let mut valid = Set::new();
            let mut timestamps = Map::new();
            let extra: Vec<String> = read("acp-workspaces.json");
            let extra: Vec<_> = extra
                .iter()
                .map(|s| normalize_path(s))
                .filter(|s| s.len() > 3)
                .collect();
            for p in &paths {
                let f = p.join("conversation_summaries.db");
                if !f.exists() {
                    continue;
                }
                let d = db(&f)?;
                let mut q=d.prepare("SELECT conversation_id,workspace_uris,parent_conversation_id,last_modified_time,source FROM conversation_summaries WHERE last_modified_time>=datetime(?1,'unixepoch','-1 day')")?;
                let mut rows = q.query([start(7)])?;
                while let Some(r) = rows.next()? {
                    let sid: String = r.get(0)?;
                    if !valid_uuid(&sid) {
                        continue;
                    }
                    let workspace: String = r.get(1)?;
                    let parent: String = r.get(2)?;
                    let updated: String = r.get(3)?;
                    let source: String = r.get(4)?;
                    let path = normalize_path(&workspace);
                    let local = self.seen[1]
                        && (path.contains("cocoabot-acp-")
                            || path.contains("cocoabotbridge/")
                            || path.contains("cocoabot-bridge/"));
                    let identified = source
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|s| s.eq_ignore_ascii_case("acp"))
                        || extra.iter().any(|w| path.contains(w))
                        || path.contains("cocoabot-acp-");
                    if local || self.ledger.bridge_ids.contains(&uid(&sid)) {
                        cocoa.insert(sid.clone());
                    } else if identified {
                        protocol.insert(sid.clone());
                    }
                    if !matches!(workspace.trim(), "" | "[]" | "null") || identified {
                        valid.insert(sid.clone());
                    }
                    timestamps
                        .entry(sid.clone())
                        .and_modify(|s: &mut String| {
                            if &updated > s {
                                *s = updated.clone()
                            }
                        })
                        .or_insert(updated);
                    pending.push((
                        p.join("brain")
                            .join(&sid)
                            .join(".system_generated/logs/transcript_full.jsonl"),
                        sid,
                        parent,
                    ));
                }
            }
            loop {
                let before = (cocoa.len(), protocol.len());
                for (_, id, parent) in &pending {
                    if cocoa.contains(parent) {
                        cocoa.insert(id.clone());
                    } else if protocol.contains(parent) {
                        protocol.insert(id.clone());
                    }
                }
                if before == (cocoa.len(), protocol.len()) {
                    break;
                }
            }
            valid.extend(cocoa.iter().cloned());
            valid.extend(protocol.iter().cloned());
            self.ledger.bridge_ids.extend(cocoa.iter().map(|s| uid(s)));
            self.ledger
                .other_acp
                .extend(protocol.iter().map(|s| uid(s)));
            self.ag_cache = pending
                .into_iter()
                .filter(|(_, sid, _)| valid.contains(sid))
                .map(|(p, s, _)| (p, s))
                .collect();
            let mut next = Map::new();
            for (path, id) in &self.ag_cache {
                let recent = timestamps.get(id).is_some_and(|t| t >= &recent_cut);
                if self.ag_times.get(id) != timestamps.get(id)
                    || recent
                    || self.ag_recent.contains_key(path)
                {
                    if path.is_file() {
                        next.insert(path.clone(), id.clone());
                    }
                }
            }
            self.ag_recent = next;
            self.ag_valid = valid;
            self.ag_skip = cocoa;
            self.stamps.insert("ag".into(), sig);
            self.last_index = now();
            self.stamps.remove("cc");
            self.ag_times = timestamps;
        }
        let mut done = Vec::new();
        for (p, s) in self.ag_recent.clone() {
            if p.is_file() {
                self.log(&p, 2, &s)?;
                if self.cur.get(&p).is_some_and(|x| x.modern) && self.ag_primary.insert(s.clone()) {
                    self.stamps.remove("cc");
                }
            }
            if self.ag_times.get(&s).is_some_and(|t| t < &recent_cut) {
                done.push(p)
            }
        }
        for p in done {
            self.ag_recent.remove(&p);
        }
        Ok(())
    }
    fn cc(&mut self) -> Result<()> {
        let p = self.home.join(".cc-switch/cc-switch.db");
        if !p.exists() {
            return Ok(());
        }
        self.seen[9] = true;
        let sig = sign(&p);
        if self.stamps.get("cc") == Some(&sig) {
            return Ok(());
        }
        let d = db(&p)?;
        let mut q=d.prepare("SELECT request_id,session_id,model,input_tokens,cache_read_tokens,output_tokens,created_at,cache_creation_tokens,input_token_semantics,app_type FROM proxy_request_logs WHERE app_type IN ('agy','zcode') AND data_source IN ('agy_session','zcode_session') AND created_at>=?1")?;
        let mut rows = q.query([start(7)])?;
        let (mut excluded, mut unknown, mut matched, mut fallback) = (0, 0, 0, 0);
        let mut agcc = vec![];
        let mut unresolved = Map::<String, usize>::new();
        while let Some(r) = rows.next()? {
            let id = r.get_ref(0)?.as_str()?;
            let sid = r.get::<_, Option<String>>(1)?.unwrap_or_default();
            let i = if r.get_ref(9)?.as_str()? == "agy" {
                2
            } else {
                9
            };
            if i == 2 {
                let is_local =
                    self.ledger.bridge_ids.contains(&uid(&sid)) || self.ag_skip.contains(&sid);
                if is_local {
                    excluded += 1
                }
                if !is_local && !self.ag_valid.contains(&sid) {
                    unknown += 1;
                    *unresolved.entry(sid.clone()).or_default() += 1;
                } else if self.ag_primary.contains(&sid) {
                    if !is_local {
                        matched += 1
                    }
                    continue;
                } else if !is_local {
                    fallback += 1
                }
            }
            let read: u64 = r.get(4)?;
            let writes: u64 = r.get(7)?;
            let input: u64 = r.get(3)?;
            let f = if r.get::<_, i64>(8)? == 1 {
                input.saturating_sub(read)
            } else {
                input + writes
            };
            let u = usage(f, read, r.get(5)?, 0, writes);
            let at = r.get::<_, i64>(6)?;
            let m = r.get::<_, String>(2)?;
            if i == 2 {
                self.ledger.ag_owner.insert(uid(id), uid(&sid));
                agcc.push((id.to_owned(), at, u, m, sid))
            } else {
                self.ledger.put(i, id, at, u, m, false)
            }
        }
        drop(rows);
        drop(q);
        drop(d);
        // Never keep a SQLite reader open during file fallback.
        for (sid, count) in unresolved {
            if valid_uuid(&sid) && bridge_tools(&self.home, &sid) {
                self.ledger.bridge_ids.insert(uid(&sid));
                excluded += count;
                unknown -= count;
            }
        }
        let mut keep = Set::new();
        self.audit.acp_fallback = 0;
        for (id, at, u, m, sid) in agcc {
            let is_local = self.ledger.bridge_ids.contains(&uid(&sid));
            if !is_local && !self.ag_valid.contains(&sid) {
                continue;
            }
            if is_local {
                self.audit.acp_fallback += 1
            }
            keep.insert(uid(&id));
            self.ledger.put(2, &id, at, u, m, true);
        }
        self.ledger.data[2].retain(|k, e| !e.aux || keep.contains(k));
        self.ledger
            .ag_owner
            .retain(|k, _| self.ledger.data[2].contains_key(k));
        self.audit.excluded = excluded;
        self.audit.unknown = unknown;
        self.audit.matched = matched;
        self.audit.fallback = fallback;
        self.audit.coverage = self.ag_primary.len();
        self.stamps.insert("cc".into(), sig);
        self.changed();
        Ok(())
    }
    fn files(&mut self, i: usize) -> Result<()> {
        let (base,depth)=match i{
 0=>(".codex/sessions",5),3=>(".dsh/sessions",4),4=>(".claude/projects",6),6=>(".gemini/tmp",3),
 7=>("AppData/Roaming/Cursor/User/globalStorage/hybridtalentcomputing.cline-chinese/tasks",2),
 8=>(".lmstudio/conversations",1),_=>unreachable!()};
        let mut roots = vec![self.home.join(base)];
        if i == 0 {
            roots.push(self.home.join(".codex/archived_sessions"))
        }
        if i == 7 {
            for editor in ["Code", "Cursor"] {
                for ext in [
                    "saoudrizwan.claude-dev",
                    "hybridtalentcomputing.cline-chinese",
                ] {
                    let dir = self.home.join(format!(
                        "AppData/Roaming/{editor}/User/globalStorage/{ext}/tasks"
                    ));
                    if !roots.contains(&dir) {
                        roots.push(dir)
                    }
                }
            }
        }
        let mut err = false;
        let mut ds = 0;
        let mut scanned = false;
        let cutoff = start(7);
        for root in roots {
            if !root.is_dir() {
                continue;
            }
            self.seen[i] = true;
            let watch = self
                .watchers
                .entry(root.clone())
                .or_insert_with(|| FolderWatch::start(&root));
            if !watch.changed() {
                continue;
            }
            scanned = true;
            for entry in walkdir::WalkDir::new(&root)
                .max_depth(depth)
                .into_iter()
                .filter_entry(|e| {
                    let f = e.file_name().to_string_lossy();
                    if i == 3 && e.depth() > 0 && e.file_type().is_dir() && is_bridge(e.path()) {
                        return false;
                    }
                    if e.file_type().is_dir() && i == 6 && e.depth() == 2 {
                        return f == "chats";
                    }
                    !matches!(
                        f.as_ref(),
                        "node_modules"
                            | "cache"
                            | ".git"
                            | "tool-results"
                            | "snapshots"
                            | "artifacts"
                            | "checkpoints"
                            | "attachments"
                    )
                })
                .flatten()
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let p = entry.path();
                let name = entry.file_name().to_string_lossy();
                let ok = match i {
                    0 => name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"),
                    3 => name.ends_with(".jsonl.zstd"),
                    4 => name.ends_with(".jsonl"),
                    6 => {
                        name.starts_with("session-")
                            && (name.ends_with(".json") || name.ends_with(".jsonl"))
                    }
                    7 => name == "ui_messages.json",
                    8 => name.ends_with(".json"),
                    _ => false,
                };
                if !ok {
                    continue;
                }
                if fstamp(p) < cutoff as u128 * 1000000000 {
                    continue;
                }
                if i == 3 && is_bridge(p) {
                    ds += 1;
                    continue;
                }
                if self.log(p, i, "").is_err() {
                    err = true
                }
            }
            if let Some(w) = self.watchers.get_mut(&root) {
                w.1 = if err { 0 } else { now() }
            }
        }
        if i == 3 && scanned {
            self.audit.dsh_bridge = ds
        }
        if err {
            anyhow::bail!("busy")
        }
        Ok(())
    }
    fn log(&mut self, p: &Path, i: usize, session: &str) -> Result<()> {
        let size = fs::metadata(p)?.len();
        let stamp = fstamp(p);
        if let Some(old) = self.cur.get(p) {
            if old.stamp == stamp && old.size == size {
                return Ok(());
            }
        }
        let mut file = File::open(p)?;
        let ext = p.extension().and_then(|v| v.to_str()).unwrap_or_default();
        let mut cur = self.cur.remove(p).unwrap_or_default();
        let hash = uid(&p.to_string_lossy());
        if matches!(i, 7 | 8) || ext == "json" {
            let j: V = serde_json::from_reader(BufReader::new(file))?;
            self.whole(i, &j, hash, (stamp / 1000000000) as i64);
        } else {
            let compressed = ext == "zst" || ext == "zstd";
            let mut append = false;
            if !compressed && cur.size > 0 && size > cur.size && !cur.tail.is_empty() {
                file.seek(SeekFrom::Start(cur.size - cur.tail.len() as u64))?;
                let mut bytes = vec![0; cur.tail.len()];
                file.read_exact(&mut bytes)?;
                append = bytes == cur.tail;
            }
            if !append {
                cur = Cursor {
                    sid: if session.is_empty() {
                        hash.to_string()
                    } else {
                        session.into()
                    },
                    ..Default::default()
                };
                file.rewind()?
            }
            if !compressed {
                let pos = file.stream_position()?;
                file.seek(SeekFrom::Start(size.saturating_sub(128)))?;
                cur.tail.clear();
                file.by_ref().take(128).read_to_end(&mut cur.tail)?;
                file.seek(SeekFrom::Start(pos))?;
            }
            let reader: Box<dyn Read> = if compressed {
                Box::new(zstd::Decoder::new(file)?)
            } else {
                Box::new(file)
            };
            let mut rd = BufReader::new(reader);
            let mut line = vec![];
            while rd.read_until(b'\n', &mut line)? > 0 {
                // A writer can stop before even the event type or a UTF-8 character.
                // Never advance past an incomplete final line.
                if !line.ends_with(b"\n")
                    && !line.iter().all(u8::is_ascii_whitespace)
                    && serde_json::from_slice::<serde::de::IgnoredAny>(&line).is_err()
                {
                    anyhow::bail!("partial")
                }
                if let Ok(t) = std::str::from_utf8(&line) {
                    let consider = match i {
                        0 => {
                            t.contains("\"token_usage_record\"")
                                || t.contains("\"session_meta\"")
                                || t.contains("\"turn_context\"")
                                || (!cur.modern && t.contains("\"token_count\""))
                        }
                        2 => t.contains("\"input_tokens\"") || t.contains("\"output_tokens\""),
                        3 => t.contains("\"session\"") || t.contains("\"usage\""),
                        4 => t.contains("\"usage\""),
                        _ => true,
                    };
                    if consider {
                        if let Ok(v) = serde_json::from_str::<V>(t) {
                            self.line(i, &v, &mut cur, hash)
                        } else if !t.ends_with('\n') {
                            anyhow::bail!("partial")
                        }
                    }
                }
                line.clear()
            }
        }
        cur.size = size;
        cur.stamp = stamp;
        self.cur.insert(p.to_owned(), cur);
        self.changed();
        Ok(())
    }
    fn line(&mut self, i: usize, j: &V, c: &mut Cursor, hash: u64) {
        match i {
            0 => {
                let o = &j["payload"];
                let kind = st(&j["type"]);
                if kind == "session_meta" {
                    if let Some(id) = o["id"].as_str() {
                        c.sid = id.into()
                    }
                    return;
                }
                if kind == "turn_context" {
                    c.model = model(&o["model"]);
                    return;
                }
                let record = kind == "token_usage_record";
                let (u, cum) = if record {
                    c.modern = true;
                    (&o["usage"], n(&o["thread_token_usage"]["total_tokens"]))
                } else if st(&o["type"]) == "token_count" && !c.modern {
                    (
                        &o["info"]["last_token_usage"],
                        n(&o["info"]["total_token_usage"]["total_tokens"]),
                    )
                } else {
                    return;
                };
                if !record && (cum == 0 || cum == c.last) {
                    return;
                }
                c.last = cum;
                let read = n(&u["cached_input_tokens"]);
                let f = n(&u["input_tokens"]).saturating_sub(read);
                let m = if o["model"].is_string() {
                    model(&o["model"])
                } else {
                    c.model.clone()
                };
                let key = if cum > 0 {
                    format!("{}:{cum}", c.sid)
                } else {
                    format!("{}:{}", c.sid, o["response_id"])
                };
                self.ledger.put(
                    0,
                    &key,
                    ts(&j["timestamp"]),
                    usage(
                        f,
                        read,
                        n(&u["output_tokens"]),
                        n(&u["reasoning_output_tokens"]),
                        n(&u["cache_write_input_tokens"]),
                    ),
                    m,
                    false,
                );
            }
            2 => {
                let u = usage(
                    n(&j["input_tokens"]),
                    n(&j["cache_read_tokens"]),
                    n(&j["output_tokens"]),
                    0,
                    0,
                );
                if u.total(true) == 0 {
                    return;
                }
                c.modern = true;
                let key = format!("agy:{}:{}", c.sid, j["step_index"]);
                self.ledger.ag_owner.insert(uid(&key), uid(&c.sid));
                self.ledger
                    .put(2, &key, ts(&j["created_at"]), u, model(&j["model"]), false)
            }
            3 => {
                if j["type"] == "session" {
                    c.skip = marker(st(&j["cwd"]));
                    if let Some(id) = j["id"].as_str() {
                        c.sid = id.into()
                    }
                    return;
                }
                if c.skip || j["type"] != "assistant/message" {
                    return;
                }
                let d = &j["data"];
                let u = &d["usage"];
                let r = n(&u["cacheReadTokens"]);
                let w = n(&u["cacheWriteTokens"]);
                let o = n(&u["outputTokens"]);
                let raw = n(&u["inputTokens"]);
                let f = if n(&u["totalTokens"]) == raw + o && raw >= r {
                    raw - r
                } else {
                    raw + w
                };
                self.ledger.put(
                    3,
                    &format!("{}:{}:{}", c.sid, d["turn"], d["step"]),
                    ts(&j["time"]),
                    usage(f, r, o, 0, w),
                    model(&d["message"]["source"]["model"]),
                    false,
                )
            }
            4 => {
                let msg = &j["message"];
                let u = &msg["usage"];
                if msg["role"] != "assistant" || u.is_null() {
                    return;
                }
                let w = n(&u["cache_creation_input_tokens"]);
                let key = if let Some(id) = msg["id"].as_str() {
                    format!("{}:{id}", j["requestId"])
                } else {
                    j["uuid"].to_string()
                };
                self.ledger.put(
                    4,
                    &key,
                    ts(&j["timestamp"]),
                    usage(
                        n(&u["input_tokens"]) + w,
                        n(&u["cache_read_input_tokens"]),
                        n(&u["output_tokens"]),
                        n(&u["output_tokens_details"]["thinking_tokens"]),
                        w,
                    ),
                    model(&msg["model"]),
                    false,
                )
            }
            6 => {
                if let Some(list) = j["$set"]["messages"].as_array() {
                    for child in list {
                        self.line(6, child, c, hash)
                    }
                    return;
                }
                if let Some(id) = j["sessionId"].as_str() {
                    c.sid = id.to_owned()
                }
                let m = if j["message"].is_object() {
                    &j["message"]
                } else {
                    j
                };
                let t = &m["tokens"];
                if t.is_null() {
                    return;
                }
                let a = n(&t["input"]);
                let cached = n(&t["cached"]);
                let think = n(&t["thoughts"]);
                let out = n(&t["output"]);
                let total = n(&t["total"]);
                let f = if total >= a + cached + out + think && cached > 0 {
                    a
                } else {
                    a.saturating_sub(cached)
                };
                self.ledger.put(
                    6,
                    &format!("{}:{}:{}", c.sid, m["id"], m["timestamp"]),
                    ts(&m["timestamp"]),
                    usage(
                        f,
                        cached,
                        if total == a + out { out } else { out + think },
                        think,
                        0,
                    ),
                    model(&m["model"]),
                    false,
                )
            }
            _ => {
                let _ = hash;
            }
        }
    }
    fn whole(&mut self, i: usize, j: &V, hash: u64, mtime: i64) {
        if i == 6 {
            let mut c = Cursor {
                sid: hash.to_string(),
                ..Default::default()
            };
            for m in arr(&j["messages"]) {
                self.line(i, m, &mut c, hash)
            }
        }
        if i == 7 {
            for m in arr(j) {
                if m["say"] != "api_req_started" {
                    continue;
                }
                let Ok(t) = serde_json::from_str::<V>(st(&m["text"])) else {
                    continue;
                };
                let w = n(&t["cacheWrites"]);
                self.ledger.put(
                    i,
                    &format!("{hash}:{}", m["ts"]),
                    ts(&m["ts"]),
                    usage(
                        n(&t["tokensIn"]) + w,
                        n(&t["cacheReads"]),
                        n(&t["tokensOut"]),
                        0,
                        w,
                    ),
                    model(&t["model"]),
                    false,
                )
            }
        }
        if i == 8 {
            for (a, m) in arr(&j["messages"]).iter().enumerate() {
                for (b, v) in arr(&m["versions"]).iter().enumerate() {
                    for (k, s) in arr(&v["steps"]).iter().enumerate() {
                        let g = &s["genInfo"];
                        let t = &g["stats"];
                        if !t.is_object() {
                            continue;
                        }
                        let at = [
                            ts(&t["timestamp"]),
                            ts(&s["createdAt"]),
                            ts(&v["createdAt"]),
                            ts(&j["assistantLastMessagedAt"]),
                            mtime,
                        ]
                        .into_iter()
                        .find(|&n| n > 0)
                        .unwrap_or(mtime);
                        let key = format!("{hash}-{a}-{b}-{k}");
                        if self.ledger.data[8].contains_key(&uid(&key)) {
                            continue;
                        }
                        self.ledger.put(
                            i,
                            &key,
                            at,
                            usage(
                                n(&t["promptTokensCount"]),
                                0,
                                n(&t["predictedTokensCount"]),
                                0,
                                0,
                            ),
                            model(&g["identifier"]),
                            false,
                        )
                    }
                }
            }
        }
    }
}
fn arr(j: &V) -> &[V] {
    j.as_array().map(|v| v.as_slice()).unwrap_or_default()
}
fn normalize_path(s: &str) -> String {
    s.to_ascii_lowercase()
        .replace("%3a", ":")
        .replace("%20", " ")
        .replace("%2d", "-")
        .replace("%5c", "/")
        .replace("%2f", "/")
        .replace(char::from(92), "/")
}
fn bridge_tools(home: &Path, sid: &str) -> bool {
    for profile in ["antigravity-cli", "antigravity", "antigravity-ide"] {
        let path = home
            .join(".gemini")
            .join(profile)
            .join("brain")
            .join(sid)
            .join(".system_generated/logs/transcript_full.jsonl");
        let Ok(file) = File::open(path) else { continue };
        let mut read = false;
        let mut submit = false;
        for raw in BufReader::new(file.take(8 * 1024 * 1024))
            .lines()
            .map_while(Result::ok)
        {
            if !raw.contains("tool_calls") || !raw.contains("cocoa_context_") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<V>(&raw) else {
                continue;
            };
            if v["source"] != "MODEL" {
                continue;
            }
            let calls = v["tool_calls"].to_string();
            read |= calls.contains("cocoa_context_cocoa_read_context");
            submit |= calls.contains("cocoa_context_cocoa_submit_reply");
            if read && submit {
                return true;
            }
        }
    }
    false
}
fn valid_uuid(s: &str) -> bool {
    s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}
fn bridge_usage(j: &V) -> Option<Usage> {
    if ![
        "inputTokens",
        "cachedReadTokens",
        "outputTokens",
        "thoughtTokens",
    ]
    .iter()
    .any(|k| j[k].is_number())
    {
        return None;
    }
    Some(usage(
        n(&j["inputTokens"]),
        n(&j["cachedReadTokens"]),
        n(&j["outputTokens"]),
        n(&j["thoughtTokens"]),
        0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn empty() -> Engine {
        let mut e = Engine::new();
        e.ledger = Ledger::default();
        e
    }
    #[test]
    fn cocoa_read_is_separate_and_thought_is_in_output() {
        let j = json!({"inputTokens":100,"cachedReadTokens":900,"outputTokens":45,"thoughtTokens":32,"contextTokens":1045});
        let u = bridge_usage(&j).unwrap();
        assert_eq!(u.total(false), 145);
        assert_eq!(u.total(true), 1045);
        assert_eq!(u.rate(), "90.0%");
        assert!(bridge_usage(&json!({"fallback":true})).is_none());
        assert_eq!(
            model(&json!({"model":"test-model","provider":"test"})),
            "test-model"
        );
    }
    #[test]
    fn codex_does_not_add_cumulative_counts() {
        let mut e = empty();
        let mut c = Cursor::default();
        let u = json!({"input_tokens":1200,"cached_input_tokens":1100,"output_tokens":20,"reasoning_output_tokens":14});
        let repeat = json!({"timestamp":now(),"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":u,"total_token_usage":{"total_tokens":1220}}}});
        for _ in 0..3 {
            e.line(0, &repeat, &mut c, 1)
        }
        e.line(0,&json!({"timestamp":now(),"type":"token_usage_record","payload":{"model":"m","usage":u,"thread_token_usage":{"total_tokens":1220}}}),&mut c,1);
        e.line(0, &repeat, &mut c, 1);
        let v = e.view();
        assert_eq!(v.period[0][0].count, 1);
        assert_eq!(v.total(0).total(false), 120);
        assert_eq!(v.total(0).total(true), 1220);
    }
    #[test]
    fn tool_adapters() {
        let mut e = empty();
        let mut c = Cursor::default();
        for o in [1, 4] {
            e.line(4,&json!({"timestamp":now(),"message":{"id":"a","role":"assistant","usage":{"input_tokens":10,"output_tokens":o,"cache_creation_input_tokens":7,"cache_read_input_tokens":90}}}),&mut c,2)
        }
        e.line(3,&json!({"type":"assistant/message","time":now()*1000,"data":{"turn":1,"step":1,"usage":{"inputTokens":13,"cacheReadTokens":95,"outputTokens":8,"totalTokens":116}}}),&mut c,3);
        e.line(6,&json!({"$set":{"messages":[{"id":"gem","timestamp":now(),"tokens":{"input":100,"output":2,"thoughts":7,"cached":90,"total":109}}]}}),&mut c,0);
        e.whole(7,&json!([{"ts":now()*1000,"say":"api_req_started","text":json!({"tokensIn":12,"tokensOut":4,"cacheReads":100}).to_string()}]),1,now());
        e.whole(8,&json!({"messages":[{"versions":[{"steps":[{"genInfo":{"stats":{"promptTokensCount":11,"predictedTokensCount":33}}}]}]}]}),1,now());
        let v = e.view();
        for (ix, total) in [(4, 21), (3, 21), (6, 19), (7, 16), (8, 44)] {
            assert_eq!(v.period[1][ix].u.total(false), total)
        }
        assert_eq!(v.period[1][4].count, 1);
    }
    #[test]
    fn native_over_cc_and_orphans_fail_closed() {
        let mut e = empty();
        let root = state_dir().join(format!("qa-{}", std::process::id()));
        let dir = root.join(".cc-switch");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("cc-switch.db");
        let d = Connection::open(&file).unwrap();
        d.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE proxy_request_logs(request_id,session_id,model,input_tokens,cache_read_tokens,output_tokens,created_at,cache_creation_tokens,input_token_semantics,app_type,data_source);").unwrap();
        for id in ["cocoa", "code", "unverified", "cc_only"] {
            d.execute("INSERT INTO proxy_request_logs VALUES(?1,?1,'model',100,900,1,?2,0,2,'agy','agy_session')",rusqlite::params![id,now()]).unwrap();
        }
        let conn = db(&file).unwrap();
        assert!(conn.is_readonly("main").unwrap());
        assert!(conn.execute("DELETE FROM proxy_request_logs", []).is_err());
        drop(conn);
        e.home = root.clone();
        e.ag_skip.insert("cocoa".into());
        e.ledger.bridge_ids.insert(uid("cocoa"));
        e.seen[1] = true;
        e.ag_valid.extend(["cc_only".into(), "code".into()]);
        e.ag_primary.insert("code".into());
        e.cc().unwrap();
        assert_eq!(
            (
                e.audit.excluded,
                e.audit.unknown,
                e.audit.matched,
                e.audit.fallback
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(e.view().period[0][2].u.total(false), 101);
        assert_eq!(e.view().period[0][1].u.total(false), 101);
        assert!(marker("file:///C%3A/Temp/cocoabot-acp-zz/"));
        assert!(marker("C:\\Data\\CocoaBotBridge\\accounts"));
        drop(d);
        let _ = fs::remove_file(file);
        let _ = fs::remove_dir(dir);
        let _ = fs::remove_dir(root);
    }
    #[test]
    fn separate_acp_from_editor_and_bridge_turns() {
        let mut e = empty();
        e.seen[1] = true;
        e.ledger.bridge_ids.insert(uid("bot"));
        e.ledger.other_acp.insert(uid("other"));
        for (sid, n) in [("editor", 2), ("bot", 3), ("other", 4)] {
            for k in 0..n {
                let key = format!("{sid}-{k}");
                e.ledger
                    .put(2, &key, now(), usage(9, 90, 1, 0, 0), "m".into(), false);
                e.ledger.ag_owner.insert(uid(&key), uid(sid));
            }
        }
        e.ledger
            .put(1, "turn", now(), usage(27, 270, 3, 0, 0), "m".into(), false);
        let v = e.view();
        assert_eq!(v.total(0).total(false), 90);
        assert_eq!(v.total(0).total(true), 900);
        assert_eq!(v.period[0][1].count, 3);
        assert_eq!(v.period[0][2].count, 2);
        assert_eq!(v.period[0][N].count, 4);
        assert_eq!(v.bridge[0].count, 1);
        e.seen[1] = false;
        let w = e.view();
        assert!(!w.tools().contains(&1));
        assert_eq!(w.period[0][N].count, 7);
        assert_eq!(w.total(0).total(false), 90)
    }
    #[test]
    fn yesterday_does_not_count_today() {
        let mut e = empty();
        e.ledger.put(
            0,
            "test",
            start(1) - 1,
            usage(8, 80, 1, 0, 0),
            "m".into(),
            false,
        );
        assert_eq!(e.view().total(0).total(true), 0);
        assert_eq!(e.view().total(1).total(true), 89)
    }
}

#[cfg(test)]
mod integration {
    use super::*;
    use serde_json::json;
    #[test]
    fn bridge_accounts_and_model_join() -> Result<()> {
        let mut e = Engine::new();
        e.ledger = Ledger::default();
        let temp = state_dir().join(format!("qa-bridge-{}", std::process::id()));
        e.local = temp.clone();
        let accounts = temp.join("CocoaBotBridge/accounts");
        for id in ["23", "24"] {
            let a = accounts.join(id);
            fs::create_dir_all(&a)?;
            let db = Connection::open(a.join("cocoa.sqlite"))?;
            db.execute_batch(
                "CREATE TABLE flows(seq INTEGER PRIMARY KEY,channel TEXT,at INTEGER,event TEXT);",
            )?;
            for (k,j) in [
              json!({"id":"aa","stage":"model-request","model":{"model":"stable","provider":"qa"}}),
              json!({"id":"aa","stage":"model-usage","inputTokens":100,"cachedReadTokens":400,"outputTokens":40,"thoughtTokens":38}),
              json!({"id":"aa","stage":"ambient-precheck","inputTokens":20,"cachedReadTokens":30,"outputTokens":4,"thoughtTokens":3}),
              json!({"id":"bb","stage":"ambient-precheck","fallback":true}),
              json!({"id":"cc","stage":"admitted","inputTokens":10})
            ].iter().enumerate(){
                db.execute("INSERT INTO flows VALUES(?,?,?,?)",rusqlite::params![k as i64,"x",now()*1000,j.to_string()])?;
            }
        }
        e.bridge()?;
        e.stamps.clear();
        e.bridge()?;
        let v = e.view();
        let t = &v.bridge[0];
        assert_eq!((t.count, t.checks, v.audit.no_usage), (4, 2, 2));
        assert_eq!(t.models["stable"].total(true), 1080);
        assert_eq!(t.u.total(false), 328);
        assert_eq!(t.u.total(true), 1188);
        for id in ["23", "24"] {
            let p = accounts.join(id);
            fs::remove_file(p.join("cocoa.sqlite"))?;
            fs::remove_dir(p)?;
        }
        fs::remove_dir(accounts)?;
        fs::remove_dir(temp.join("CocoaBotBridge"))?;
        fs::remove_dir(temp)?;
        Ok(())
    }
    #[test]
    fn legacy_pair_filter() -> Result<()> {
        let h = state_dir().join(format!("qa-pair-{}", std::process::id()));
        let id = "aaaa0000-aaaa-aaaa-bbbb-111111111111";
        let log = h
            .join(".gemini/antigravity-cli/brain")
            .join(id)
            .join(".system_generated/logs");
        fs::create_dir_all(&log)?;
        let p = log.join("transcript_full.jsonl");
        let read =
            json!({"source":"MODEL","tool_calls":[{"name":"cocoa_context_cocoa_read_context"}]});
        let write =
            json!({"source":"MODEL","tool_calls":[{"name":"cocoa_context_cocoa_submit_reply"}]});
        fs::write(&p, format!("{read}"))?;
        assert!(!bridge_tools(&h, id));
        fs::write(&p, format!("{read}\n{write}"))?;
        assert!(bridge_tools(&h, id));
        fs::remove_file(&p)?;
        for dir in log.ancestors() {
            fs::remove_dir(dir)?;
            if dir == h {
                break;
            }
        }
        Ok(())
    }
    #[test]
    fn opencode_token_shapes() -> Result<()> {
        let h = state_dir().join(format!("qa-oc-{}", std::process::id()));
        let dir = h.join(".local/share/opencode");
        fs::create_dir_all(&dir)?;
        let p = dir.join("opencode.db");
        let conn = Connection::open(&p)?;
        conn.execute_batch("CREATE TABLE message(id TEXT, time_created INTEGER, data TEXT);")?;
        for (id, total) in [("incl", 120), ("extra", 130)] {
            let j = json!({"role":"assistant","modelID":id,"tokens":{"total":total,"input":10,"output":20,"reasoning":10,"cache":{"read":80,"write":10}}});
            conn.execute(
                "INSERT INTO message VALUES(?,?,?)",
                rusqlite::params![id, now() * 1000, j.to_string()],
            )?;
        }
        drop(conn);
        let mut e = Engine::new();
        e.ledger = Ledger::default();
        e.home = h.clone();
        e.open_code()?;
        let v = e.view();
        assert_eq!(v.total(0).total(true), 250);
        assert_eq!(v.total(0).total(false), 90);
        fs::remove_file(p)?;
        for path in dir.ancestors() {
            fs::remove_dir(path)?;
            if path == h {
                break;
            }
        }
        Ok(())
    }
    #[test]
    fn append_incomplete_then_complete() -> Result<()> {
        let mut e = Engine::new();
        e.ledger = Ledger::default();
        fs::create_dir_all(state_dir())?;
        let file = state_dir().join(format!("qa-{}.jsonl", std::process::id()));
        let a = json!({"timestamp":now(),"type":"token_usage_record","payload":{"thread_token_usage":{"total_tokens":25},"usage":{"input_tokens":20,"output_tokens":5}}});
        let b = json!({"timestamp":now(),"type":"token_usage_record","payload":{"thread_token_usage":{"total_tokens":50},"usage":{"input_tokens":18,"output_tokens":7}}});
        let part = b.to_string();
        fs::write(&file, format!("{a}\n{}", &part[..part.len() - 2]))?;
        assert!(e.log(&file, 0, "").is_err());
        fs::write(&file, format!("{a}\n{b}\n"))?;
        e.log(&file, 0, "")?;
        assert_eq!(e.view().total(0).total(true), 50);
        let zipped = state_dir().join(format!("qa-{}.zst", std::process::id()));
        let z = zstd::encode_all(File::open(&file)?, 1)?;
        fs::write(&zipped, z)?;
        e.ledger = Ledger::default();
        e.log(&zipped, 0, "")?;
        assert_eq!(e.view().total(0).total(true), 50);
        fs::remove_file(file)?;
        fs::remove_file(zipped)?;
        Ok(())
    }
}
