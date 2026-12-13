//! Stamps pdm-mcp.exe with Windows file properties (Details tab), so the
//! program shows a name, a publisher and a version when someone inspects it.
//!
//! This is cosmetic: if the resource compiler is missing, the build still
//! succeeds and only prints a warning.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "PDM MCP Server");
        res.set("FileDescription", "MCP server for Persian Download Manager");
        res.set("CompanyName", "Reza HosseiniZadeh");
        res.set("LegalCopyright", "Copyright 2026 Reza HosseiniZadeh");
        res.set("OriginalFilename", "pdm-mcp.exe");
        res.set("InternalName", "pdm-mcp.exe");
        // English (United States), so Explorer does not show "Language Neutral".
        res.set_language(0x0409);
        // FileVersion and ProductVersion default to the version in Cargo.toml.
        if let Err(e) = res.compile() {
            println!("cargo:warning=version resource not embedded in pdm-mcp.exe: {e}");
        }
    }
}
