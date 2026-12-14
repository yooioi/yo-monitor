fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        use sha2::{Digest, Sha256};
        for file in [
            "../collector/Program.cs",
            "../collector/DriverSetup.cs",
            "../collector/PawnIO_setup.exe",
            "../collector/Collector.csproj",
        ] {
            println!("cargo:rerun-if-changed={file}");
        }
        let status = std::process::Command::new("dotnet")
            .args([
                "publish",
                "../collector/Collector.csproj",
                "-c",
                "Release",
                "-o",
                "target/collector",
            ])
            .status()
            .expect("需要 .NET 10 SDK 编译 Windows 采集器");
        assert!(status.success(), "采集器编译失败");
        std::fs::create_dir_all("resources").unwrap();
        let dest = "resources/yo-monitor-collector.exe";
        std::fs::copy("target/collector/yo-monitor-collector.exe", dest).unwrap();
        let hash = Sha256::digest(std::fs::read(dest).unwrap());
        println!(
            "cargo:rustc-env=COLLECTOR_HASH={}",
            hash.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
    }
    tauri_build::build()
}
