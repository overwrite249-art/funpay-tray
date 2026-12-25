//! Draws the .exe icon at build time, so the repository needs no binary art.
#[cfg(windows)]
#[path = "src/iconart.rs"]
mod iconart;

fn main() {
    println!("cargo:rerun-if-changed=src/iconart.rs");
    #[cfg(windows)]
    windows_icon();
    // The tray service never draws a window. Loading these libraries only when
    // they are first called keeps them, and what they pull in, out of its memory.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        for dll in ["opengl32", "comdlg32", "dwmapi", "winmm", "imm32", "uxtheme"] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
        }
    }
}

#[cfg(windows)]
fn windows_icon() {
    let sizes = [16u32, 20, 24, 32, 48, 64, 128];
    let mut dir: Vec<u8> = [0u16, 1, sizes.len() as u16].iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut data = Vec::new();
    for n in sizes {
        let px = iconart::icon_rgba(n, 0, false);
        let mask_row = n.div_ceil(32) * 4;
        let bytes = 40 + n * n * 4 + mask_row * n;
        dir.extend([n as u8, n as u8, 0, 0]);
        dir.extend([1u16, 32].iter().flat_map(|v| v.to_le_bytes()));
        dir.extend(bytes.to_le_bytes());
        dir.extend((6 + 16 * sizes.len() as u32 + data.len() as u32).to_le_bytes());
        // BITMAPINFOHEADER; the height counts the color and mask halves.
        data.extend([40u32, n, n * 2].iter().flat_map(|v| v.to_le_bytes()));
        data.extend([1u16, 32].iter().flat_map(|v| v.to_le_bytes()));
        data.extend([0u8; 24]);
        for y in (0..n).rev() {
            for x in 0..n {
                let i = ((y * n + x) * 4) as usize;
                data.extend([px[i + 2], px[i + 1], px[i], px[i + 3]]);
            }
        }
        data.extend(std::iter::repeat_n(0u8, (mask_row * n) as usize));
    }
    dir.extend(data);
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.ico");
    std::fs::write(&path, dir).unwrap();
    let mut res = winresource::WindowsResource::new();
    res.set_icon(path.to_str().unwrap());
    res.set("ProductName", "FunPay Tray");
    res.set("FileDescription", "FunPay Tray");
    res.compile().expect("cannot embed the icon");
}
