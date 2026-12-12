fn main() {
    #[cfg(windows)]
    {
        // On MinGW-w64 (windows-gnu), GCC specs automatically link `default-manifest.o`
        // unless a `default-manifest.o` is found earlier on the library search path.
        // That conflicts with tauri-build's custom manifest (`.rsrc merge failure`).
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
            if let Ok(out_dir) = std::env::var("OUT_DIR") {
                let empty_src = std::path::Path::new(&out_dir).join("empty_manifest.s");
                let empty_obj = std::path::Path::new(&out_dir).join("default-manifest.o");
                if std::fs::write(&empty_src, "").is_ok() {
                    let status = std::process::Command::new("as")
                        .args([
                            empty_src.to_str().unwrap(),
                            "-o",
                            empty_obj.to_str().unwrap(),
                        ])
                        .status();
                    if matches!(status, Ok(s) if s.success()) {
                        println!("cargo:rustc-link-arg=-B{}", out_dir);
                    }
                }
            }
        }

        let mut windows = tauri_build::WindowsAttributes::new();
        windows = windows.app_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
</assembly>"#,
        );
        let attrs = tauri_build::Attributes::new().windows_attributes(windows);
        tauri_build::try_build(attrs).expect("failed to run tauri-build");
    }

    #[cfg(not(windows))]
    {
        tauri_build::build();
    }
}
