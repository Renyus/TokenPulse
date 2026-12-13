use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.ico");
    let base = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
        .join("Windows Kits/10/bin");
    let Some(rc) = std::fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .map(|p| p.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
    else {
        return;
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    if Command::new(rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&out)
        .arg("app.rc")
        .status()
        .is_ok_and(|s| s.success())
    {
        println!("cargo:rustc-link-arg={}", out.display());
    }
}
