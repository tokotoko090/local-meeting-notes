fn main() {
    if cfg!(feature = "stable") {
        println!("cargo:rerun-if-changed=tauri.conf.json");
        let mut config: serde_json::Value =
            serde_json::from_str(include_str!("tauri.conf.json")).unwrap();
        config["app"]["windows"][0]["title"] = "Local Meeting Notes".into();
        let stable = serde_json::json!({
            "productName": "Local Meeting Notes",
            "identifier": "com.localmeetingnotes.desktop",
            "bundle": {"icon": if cfg!(target_os = "macos") { ["../native/macos/AppIcon-preview.png"] } else { ["icons/stable.ico"] }},
            "app": {"windows": config["app"]["windows"]}
        });
        std::env::set_var("TAURI_CONFIG", stable.to_string());
        println!("cargo:rustc-env=TAURI_CONFIG={stable}");
    }
    tauri_build::build()
}
