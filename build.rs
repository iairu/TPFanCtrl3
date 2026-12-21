fn main() {
    println!("cargo:rerun-if-changed=assets");
    let env = |k| std::env::var(k).unwrap_or_default();
    if env("CARGO_CFG_TARGET_OS") != "windows" { return }
    // Fill in the version here: passing quoted strings to the various resource compilers is unreliable.
    let v = env("CARGO_PKG_VERSION");
    let assets = format!("{}/assets", env("CARGO_MANIFEST_DIR")).replace('\\', "/");
    let rc = std::fs::read_to_string("assets/app.rc").unwrap()
        .replace("@COMMA@", &format!("{},0", v.replace('.', ","))).replace("@VERSION@", &v).replace("@ASSETS@", &assets);
    let out = format!("{}/app.rc", env("OUT_DIR"));
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_required().unwrap();
}
