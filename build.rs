fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon_with_id("assets/icon.ico", "1");
        r.set("ProductName", "League Closer");
        r.set("FileDescription", "League Closer");
        // Who made it and where it comes from: in the properties of the file, for people and virus scanners.
        r.set("CompanyName", "ionutanin");
        r.set("LegalCopyright", "© 2026 ionutanin");
        r.set("OriginalFilename", "LeagueCloser.exe");
        r.set("InternalName", "LeagueCloser");
        r.set("Comments", "https://leaguecloser.devx.ro  Source code: https://github.com/ionutanin/leaguecloser");

        // Normal rights, made for Windows 10 and 11 (they share one ID), and sharp on every screen scaling.
        r.set_manifest(r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
<dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
</windowsSettings></application>
</assembly>"#);
        r.compile().unwrap();
        // Load Windows' own DLLs only from System32, never a planted one from the folder the .exe is in.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") { println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800"); }
    }
}
