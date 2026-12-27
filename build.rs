fn main() {
    println!("cargo:rerun-if-changed=assets/packaging/windows/notepadrs.ico");

    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/packaging/windows/notepadrs.ico");
        res.set("ProductName", "NotepadRS");
        res.set(
            "FileDescription",
            "NotepadRS — Cross-platform Rust note & code editor",
        );
        if let Err(err) = res.compile() {
            println!("cargo:warning=Failed to embed Windows icon resource: {err}");
        }
    }
}
