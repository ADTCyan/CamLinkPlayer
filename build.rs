fn main() {
    #[cfg(target_os = "windows")]
    {
        // Embed Windows VERSIONINFO metadata (Publisher: ADT) when building with MSVC (CI / release)
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            let mut res = winresource::WindowsResource::new();
            res.set("ProductName", "CamLink Player");
            res.set(
                "FileDescription",
                "CamLink Player — Ultra-low latency console & HDMI capture card monitor",
            );
            res.set("CompanyName", "ADT");
            res.set("LegalCopyright", "Copyright (c) ADT");
            res.set("OriginalFilename", "CamLinkPlayer.exe");
            res.set("InternalName", "CamLink Player");
            let _ = res.compile();
        }
    }
}
