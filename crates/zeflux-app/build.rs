fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/brand/zeflux.ico");

    #[cfg(target_os = "windows")]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("../../assets/brand/zeflux.ico");
        res.set("ProductName", "Zeflux");
        res.set(
            "FileDescription",
            "Zeflux — Native YouTube & Music Studio",
        );
        res.set("OriginalFilename", "Zeflux.exe");
        res.set("InternalName", "Zeflux");
        res.set("LegalCopyright", "Copyright (c) 2026 Zeflux Contributors");
        if let Err(err) = res.compile() {
            println!("cargo:warning=failed to embed Windows icon/version metadata: {err}");
        }
    }
}
