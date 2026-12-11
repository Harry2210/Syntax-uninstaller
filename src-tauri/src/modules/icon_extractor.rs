use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static ICON_CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

#[repr(C)]
#[allow(non_snake_case)]
struct SHFILEINFOW {
    hIcon: *mut std::ffi::c_void,
    iIcon: i32,
    dwAttributes: u32,
    szDisplayName: [u16; 260],
    szTypeName: [u16; 80],
}

#[repr(C)]
#[allow(non_snake_case)]
struct ICONINFO {
    fIcon: i32,
    xHotspot: u32,
    yHotspot: u32,
    hbmMask: *mut std::ffi::c_void,
    hbmColor: *mut std::ffi::c_void,
}

#[repr(C)]
#[allow(non_snake_case)]
struct BITMAP {
    bmType: i32,
    bmWidth: i32,
    bmHeight: i32,
    bmWidthBytes: i32,
    bmPlanes: u16,
    bmBitsPixel: u16,
    bmBits: *mut std::ffi::c_void,
}

#[repr(C)]
#[allow(non_snake_case)]
struct BITMAPINFOHEADER {
    biSize: u32,
    biWidth: i32,
    biHeight: i32,
    biPlanes: u16,
    biBitCount: u16,
    biCompression: u32,
    biSizeImage: u32,
    biXPelsPerMeter: i32,
    biYPelsPerMeter: i32,
    biClrUsed: u32,
    biClrImportant: u32,
}

#[link(name = "shell32")]
extern "system" {
    fn SHGetFileInfoW(
        pszPath: *const u16,
        dwFileAttributes: u32,
        psfi: *mut SHFILEINFOW,
        cbFileInfo: u32,
        uFlags: u32,
    ) -> usize;

    fn ExtractIconExW(
        lpszFile: *const u16,
        nIconIndex: i32,
        phiconLarge: *mut *mut std::ffi::c_void,
        phiconSmall: *mut *mut std::ffi::c_void,
        nIcons: u32,
    ) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn PrivateExtractIconsW(
        szFileName: *const u16,
        nIconIndex: i32,
        cxIcon: i32,
        cyIcon: i32,
        phicon: *mut *mut std::ffi::c_void,
        piconid: *mut u32,
        nIcons: u32,
        flags: u32,
    ) -> u32;
    fn GetIconInfo(hIcon: *mut std::ffi::c_void, piconinfo: *mut ICONINFO) -> i32;
    fn DestroyIcon(hIcon: *mut std::ffi::c_void) -> i32;
    fn GetDC(hWnd: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn ReleaseDC(hWnd: *mut std::ffi::c_void, hDC: *mut std::ffi::c_void) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn GetObjectW(
        hgdiobj: *mut std::ffi::c_void,
        cbBuffer: i32,
        lpvObject: *mut std::ffi::c_void,
    ) -> i32;
    fn DeleteObject(hObject: *mut std::ffi::c_void) -> i32;
    fn GetDIBits(
        hdc: *mut std::ffi::c_void,
        hbm: *mut std::ffi::c_void,
        start: u32,
        cLines: u32,
        lpvBits: *mut std::ffi::c_void,
        lpbmi: *mut BITMAPINFOHEADER,
        usage: u32,
    ) -> i32;
}

const SHGFI_ICON: u32 = 0x000000100;
const SHGFI_LARGEICON: u32 = 0x000000000;
const SHGFI_USEFILEATTRIBUTES: u32 = 0x000000010;
const FILE_ATTRIBUTE_NORMAL_FLAG: u32 = 0x00000080;

/// Parse and clean a raw Windows DisplayIcon or command string, extracting the clean target path and icon index.
pub fn parse_icon_target(raw: &str) -> (String, i32) {
    let mut s = raw.trim();
    let mut icon_index = 0i32;

    // 1. Handle quoted path first (may be followed by `,0` or CLI flags `--tray`)
    if let Some(after_open) = s.strip_prefix('"') {
        if let Some(end_idx) = after_open.find('"') {
            let quoted_inner = after_open[..end_idx].trim();
            let trailing = after_open[end_idx + 1..].trim();
            if let Some(after_comma) = trailing.strip_prefix(',') {
                if let Ok(idx) = after_comma.trim().parse::<i32>() {
                    icon_index = idx;
                }
            }
            s = quoted_inner;
        }
    } else {
        // 2. Unquoted string: check trailing `,index` (e.g. C:\Path\app.exe,0 or ,-101)
        if let Some(comma_pos) = s.rfind(',') {
            let remainder = s[comma_pos + 1..].trim();
            if let Ok(idx) = remainder.parse::<i32>() {
                icon_index = idx;
                s = s[..comma_pos].trim();
            }
        }
    }

    let mut expanded = expand_env_vars(s).trim().trim_matches('"').to_string();

    // 3. If the full path doesn't exist as-is and contains command-line arguments (e.g. startup commands),
    // split at the executable/resource extension boundary.
    if !expanded.is_empty() && !Path::new(&expanded).exists() {
        let low = expanded.to_lowercase();
        for ext in [
            ".exe", ".dll", ".ico", ".lnk", ".cpl", ".msc", ".bat", ".cmd", ".ps1", ".scr",
        ] {
            if let Some(idx) = low.find(ext) {
                let end = idx + ext.len();
                let next_b = expanded.as_bytes().get(end).copied();
                if next_b.is_none() || next_b == Some(b' ') || next_b == Some(b'\t') {
                    let candidate = expanded[..end].trim().to_string();
                    if Path::new(&candidate).exists() {
                        expanded = candidate;
                    }
                    break;
                }
            }
        }
    }

    (expanded, icon_index)
}

pub fn clean_icon_path(raw: &str) -> String {
    let (path, _) = parse_icon_target(raw);
    path
}

fn expand_env_vars(path_str: &str) -> String {
    let mut result = path_str.to_string();
    if result.contains('%') {
        let vars = [
            (
                "ProgramFiles",
                std::env::var("ProgramFiles").unwrap_or_default(),
            ),
            (
                "ProgramFiles(x86)",
                std::env::var("ProgramFiles(x86)").unwrap_or_default(),
            ),
            (
                "ProgramW6432",
                std::env::var("ProgramW6432").unwrap_or_default(),
            ),
            (
                "SystemRoot",
                std::env::var("SystemRoot").unwrap_or_default(),
            ),
            ("windir", std::env::var("windir").unwrap_or_default()),
            ("APPDATA", std::env::var("APPDATA").unwrap_or_default()),
            (
                "LOCALAPPDATA",
                std::env::var("LOCALAPPDATA").unwrap_or_default(),
            ),
            (
                "USERPROFILE",
                std::env::var("USERPROFILE").unwrap_or_default(),
            ),
            (
                "CommonProgramFiles",
                std::env::var("CommonProgramFiles").unwrap_or_default(),
            ),
            ("PUBLIC", std::env::var("PUBLIC").unwrap_or_default()),
        ];
        for (k, v) in &vars {
            if !v.is_empty() {
                let needle = format!("%{}%", k);
                result = result.replace(&needle, v);
            }
        }
    }
    result
}

/// Extract authentic Windows application icon into a high-res base64 data URL
pub fn extract_icon_as_base64(raw_path: &str) -> Option<String> {
    if raw_path.trim().is_empty() {
        return None;
    }

    // Direct data URL passthrough
    if raw_path.starts_with("data:image/") || raw_path.starts_with("http") {
        return Some(raw_path.to_string());
    }

    let (clean_path, icon_index) = parse_icon_target(raw_path);
    if clean_path.is_empty() {
        return None;
    }

    let cache_key = format!("{}:{}", clean_path, icon_index);

    // 1. Check in-memory cache
    {
        // Recover from a poisoned mutex instead of panicking: an earlier panic
        // during icon decoding must not permanently break every later lookup.
        let mut guard = ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(HashMap::new());
        }
        if let Some(cache) = guard.as_ref() {
            if let Some(cached) = cache.get(&cache_key) {
                return Some(cached.clone());
            }
        }
    }

    let path = Path::new(&clean_path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if path.exists() {
        // Sniff magic bytes so extensionless Windows Installer ProductIcon files (e.g. "ARPIcon")
        // are recognized properly as .ico, .png, or PE (.exe/.dll) binaries.
        let magic = std::fs::File::open(path).ok().and_then(|mut f| {
            use std::io::Read;
            let mut buf = [0u8; 8];
            f.read(&mut buf).ok().map(|n| (buf, n))
        });
        let is_ico_magic =
            matches!(magic, Some((b, n)) if n >= 4 && b[0..4] == [0x00, 0x00, 0x01, 0x00]);
        let is_png_magic = matches!(magic, Some((b, n)) if n >= 8 && b[0..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        let is_pe_magic = matches!(magic, Some((b, n)) if n >= 2 && b[0..2] == [b'M', b'Z']);

        // 2. Direct .ico file read (keeps multi-size native ICO crisp)
        if ext == "ico" || (ext.is_empty() && is_ico_magic) {
            if let Ok(bytes) = fs::read(path) {
                if !bytes.is_empty() {
                    let encoded = base64_encode(&bytes);
                    let data_url = format!("data:image/x-icon;base64,{}", encoded);
                    cache_icon(cache_key, data_url.clone());
                    return Some(data_url);
                }
            }
        }

        // 3. Direct .png or .jpg file
        if ext == "png" || ext == "jpg" || ext == "jpeg" || (ext.is_empty() && is_png_magic) {
            if let Ok(bytes) = fs::read(path) {
                if !bytes.is_empty() {
                    let mime = if ext == "jpg" || ext == "jpeg" {
                        "image/jpeg"
                    } else {
                        "image/png"
                    };
                    let encoded = base64_encode(&bytes);
                    let data_url = format!("data:{};base64,{}", mime, encoded);
                    cache_icon(cache_key, data_url.clone());
                    return Some(data_url);
                }
            }
        }

        // 4. Universal Native Win32 Shell/Resource Extract for any PE binary, shortcut, folder, or file
        if let Some(png_data_url) =
            extract_native_win32_icon(&clean_path, icon_index, true, is_pe_magic || is_ico_magic)
        {
            cache_icon(cache_key, png_data_url.clone());
            return Some(png_data_url);
        }
    } else if !ext.is_empty() {
        // Fallback: ask Windows Shell for the registered file-type icon by extension
        if let Some(png_data_url) = extract_native_win32_icon(&clean_path, 0, false, false) {
            cache_icon(cache_key, png_data_url.clone());
            return Some(png_data_url);
        }
    }

    None
}

/// Native Win32 extraction: tries 48x48 `PrivateExtractIconsW` first for crisp PE/ICO icons,
/// then `ExtractIconExW`, then `SHGetFileInfoW` (matching Windows Explorer icons for files/folders/shortcuts).
fn extract_native_win32_icon(
    clean_path: &str,
    icon_index: i32,
    exists_on_disk: bool,
    magic_is_pe_or_ico: bool,
) -> Option<String> {
    let wide: Vec<u16> = OsStr::new(clean_path)
        .encode_wide()
        .chain(Some(0))
        .collect();

    let mut hicon: *mut std::ffi::c_void = std::ptr::null_mut();

    let ext = Path::new(clean_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let is_pe_or_ico =
        magic_is_pe_or_ico || matches!(ext.as_str(), "exe" | "dll" | "ico" | "cpl" | "scr");

    if exists_on_disk && is_pe_or_ico {
        // Request crisp 48x48 icon first via PrivateExtractIconsW
        let mut icon_id = 0u32;
        let priv_res = unsafe {
            PrivateExtractIconsW(
                wide.as_ptr(),
                icon_index,
                48,
                48,
                &mut hicon,
                &mut icon_id,
                1,
                0,
            )
        };
        if priv_res == 0 || hicon.is_null() {
            hicon = std::ptr::null_mut();
            // Retry index 0 if a non-zero icon index wasn't present
            if icon_index != 0 {
                let retry_res = unsafe {
                    PrivateExtractIconsW(wide.as_ptr(), 0, 48, 48, &mut hicon, &mut icon_id, 1, 0)
                };
                if retry_res == 0 {
                    hicon = std::ptr::null_mut();
                }
            }
        }

        if hicon.is_null() {
            let mut large_icon: *mut std::ffi::c_void = std::ptr::null_mut();
            let extracted = unsafe {
                ExtractIconExW(
                    wide.as_ptr(),
                    icon_index,
                    &mut large_icon,
                    std::ptr::null_mut(),
                    1,
                )
            };
            if extracted > 0 && !large_icon.is_null() {
                hicon = large_icon;
            }
        }
    }

    if hicon.is_null() {
        let mut sfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
        let flags = if exists_on_disk {
            SHGFI_ICON | SHGFI_LARGEICON
        } else {
            SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES
        };
        let attrs = if exists_on_disk {
            0
        } else {
            FILE_ATTRIBUTE_NORMAL_FLAG
        };
        let res = unsafe {
            SHGetFileInfoW(
                wide.as_ptr(),
                attrs,
                &mut sfi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        if res != 0 && !sfi.hIcon.is_null() {
            hicon = sfi.hIcon;
        }
    }

    if hicon.is_null() {
        return None;
    }

    let png_bytes = hicon_to_png_bytes(hicon);
    unsafe {
        DestroyIcon(hicon);
    }

    png_bytes.map(|bytes| {
        let b64 = base64_encode(&bytes);
        format!("data:image/png;base64,{}", b64)
    })
}

/// Minimal CRC-32 (IEEE 802.3) for PNG chunks
fn png_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Minimal Adler-32 for uncompressed zlib DEFLATE stream in PNG IDAT
fn zlib_adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(payload);
    let mut crc_input = Vec::with_capacity(4 + payload.len());
    crc_input.extend_from_slice(tag);
    crc_input.extend_from_slice(payload);
    out.extend_from_slice(&png_crc32(&crc_input).to_be_bytes());
}

/// Convert a Windows HICON handle into a true 32-bit RGBA PNG (`data:image/png`),
/// ensuring WebView2 / Chromium preserves full alpha transparency across all icon depths.
fn hicon_to_png_bytes(hicon: *mut std::ffi::c_void) -> Option<Vec<u8>> {
    let mut icon_info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(hicon, &mut icon_info) } == 0 {
        return None;
    }

    let is_monochrome = icon_info.hbmColor.is_null();
    let hbm = if !is_monochrome {
        icon_info.hbmColor
    } else {
        icon_info.hbmMask
    };

    if hbm.is_null() {
        return None;
    }

    let mut bm: BITMAP = unsafe { std::mem::zeroed() };
    if unsafe {
        GetObjectW(
            hbm,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bm as *mut _ as *mut _,
        )
    } == 0
    {
        unsafe {
            if !icon_info.hbmColor.is_null() {
                DeleteObject(icon_info.hbmColor);
            }
            if !icon_info.hbmMask.is_null() {
                DeleteObject(icon_info.hbmMask);
            }
        }
        return None;
    }

    let width = bm.bmWidth;
    let height = if is_monochrome {
        bm.bmHeight / 2
    } else {
        bm.bmHeight
    };
    if width <= 0 || height <= 0 {
        unsafe {
            if !icon_info.hbmColor.is_null() {
                DeleteObject(icon_info.hbmColor);
            }
            if !icon_info.hbmMask.is_null() {
                DeleteObject(icon_info.hbmMask);
            }
        }
        return None;
    }

    let img_size = (width * height * 4) as usize;

    let mut bmi: BITMAPINFOHEADER = unsafe { std::mem::zeroed() };
    bmi.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.biWidth = width;
    bmi.biHeight = -height; // negative height = top-down scanlines ready for PNG
    bmi.biPlanes = 1;
    bmi.biBitCount = 32;
    bmi.biCompression = 0; // BI_RGB
    bmi.biSizeImage = img_size as u32;

    let hdc = unsafe { GetDC(std::ptr::null_mut()) };
    let mut pixels = vec![0u8; img_size];

    let lines = unsafe {
        GetDIBits(
            hdc,
            hbm,
            0,
            height as u32,
            pixels.as_mut_ptr() as *mut _,
            &mut bmi,
            0, // DIB_RGB_COLORS
        )
    };

    // If the icon has no explicit 32-bit alpha channel, apply the Windows AND mask (`hbmMask`)
    // so transparent areas stay transparent instead of becoming a solid black box.
    let has_non_zero_alpha = pixels.chunks_exact(4).any(|p| p[3] > 0);
    if lines > 0 && !has_non_zero_alpha {
        if !is_monochrome && !icon_info.hbmMask.is_null() {
            let mut mask_pixels = vec![0u8; img_size];
            let mut mask_bmi = bmi;
            let mask_lines = unsafe {
                GetDIBits(
                    hdc,
                    icon_info.hbmMask,
                    0,
                    height as u32,
                    mask_pixels.as_mut_ptr() as *mut _,
                    &mut mask_bmi,
                    0,
                )
            };
            if mask_lines > 0 {
                for (px, mk) in pixels.chunks_exact_mut(4).zip(mask_pixels.chunks_exact(4)) {
                    // In Windows icon masks: white (mk[0] != 0) = transparent, black (0) = opaque
                    if mk[0] != 0 {
                        px[0] = 0;
                        px[1] = 0;
                        px[2] = 0;
                        px[3] = 0;
                    } else {
                        px[3] = 255;
                    }
                }
            } else {
                for px in pixels.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        } else {
            for px in pixels.chunks_exact_mut(4) {
                let is_white = px[0] > 240 && px[1] > 240 && px[2] > 240;
                px[3] = if is_white { 0 } else { 255 };
            }
        }
    }

    unsafe {
        ReleaseDC(std::ptr::null_mut(), hdc);
        if !icon_info.hbmColor.is_null() {
            DeleteObject(icon_info.hbmColor);
        }
        if !icon_info.hbmMask.is_null() {
            DeleteObject(icon_info.hbmMask);
        }
    }

    if lines == 0 {
        return None;
    }

    // Encode valid 32-bit RGBA PNG (uncompressed DEFLATE stored blocks -> zero external crates)
    let w = width as usize;
    let h = height as usize;
    let mut raw_scanlines = Vec::with_capacity(h * (1 + w * 4));
    for y in 0..h {
        raw_scanlines.push(0u8); // filter type 0 (None)
        let row_start = y * w * 4;
        for x in 0..w {
            let off = row_start + x * 4;
            // Windows DIB pixel order is B, G, R, A -> PNG expects R, G, B, A
            raw_scanlines.push(pixels[off + 2]);
            raw_scanlines.push(pixels[off + 1]);
            raw_scanlines.push(pixels[off]);
            raw_scanlines.push(pixels[off + 3]);
        }
    }

    let mut zlib_stream = Vec::with_capacity(raw_scanlines.len() + 64);
    zlib_stream.push(0x78); // CMF: Deflate 32K window
    zlib_stream.push(0x01); // FLG: no preset dict, FCHECK
    for (idx, chunk) in raw_scanlines.chunks(65535).enumerate() {
        let is_last = (idx + 1) * 65535 >= raw_scanlines.len();
        zlib_stream.push(if is_last { 0x01 } else { 0x00 });
        let len = chunk.len() as u16;
        zlib_stream.extend_from_slice(&len.to_le_bytes());
        zlib_stream.extend_from_slice(&(!len).to_le_bytes());
        zlib_stream.extend_from_slice(chunk);
    }
    zlib_stream.extend_from_slice(&zlib_adler32(&raw_scanlines).to_be_bytes());

    let mut png = Vec::with_capacity(zlib_stream.len() + 64);
    png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib_stream);
    push_png_chunk(&mut png, b"IEND", &[]);
    Some(png)
}

/// Extract authentic PNG logo for modern Windows Store / UWP packages
pub fn extract_appx_icon(install_location: &str) -> Option<String> {
    if install_location.trim().is_empty() {
        return None;
    }

    let p = Path::new(install_location);
    if !p.exists() {
        return None;
    }

    let mut search_dirs = Vec::new();
    let subdirs = ["Assets", "assets", "images", "Images", "res", "resources"];
    for sub in &subdirs {
        let sub_path = p.join(sub);
        if sub_path.exists() {
            search_dirs.push(sub_path);
        }
    }
    search_dirs.push(p.to_path_buf());

    let mut candidates: Vec<(PathBuf, u32)> = Vec::new();
    let mut visited_dirs = 0usize;

    for dir in &search_dirs {
        for entry in walkdir::WalkDir::new(dir)
            .max_depth(3)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            visited_dirs += 1;
            if visited_dirs > 400 {
                break;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path().to_path_buf();
            if path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("png"))
                .unwrap_or(false)
            {
                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_lowercase();

                // Skip high-contrast, wide banners, splash screens, or tiny 16px assets
                if file_name.contains("contrast")
                    || file_name.contains("targetsize-16")
                    || file_name.contains("targetsize-24")
                    || file_name.contains("wide")
                    || file_name.contains("splash")
                {
                    continue;
                }

                let mut score = 0u32;
                if file_name.contains("altform-unplated") {
                    score += 60;
                }
                if file_name.contains("applist") {
                    score += 120;
                }
                if file_name.contains("square44x44") {
                    score += 100;
                }
                if file_name.contains("square150x150") {
                    score += 90;
                }
                if file_name.contains("logo") {
                    score += 70;
                }
                if file_name.contains("storelogo") {
                    score += 65;
                }
                if file_name.contains("targetsize-48")
                    || file_name.contains("targetsize-64")
                    || file_name.contains("targetsize-96")
                    || file_name.contains("targetsize-256")
                {
                    score += 50;
                }
                if file_name.contains("scale-200") {
                    score += 40;
                } else if file_name.contains("scale-150") || file_name.contains("scale-100") {
                    score += 20;
                }

                candidates.push((path, score));
            }
        }
    }

    if !candidates.is_empty() {
        candidates.sort_by(|a, b| b.1.cmp(&a.1));
        if let Some((best_path, _)) = candidates.first() {
            if let Ok(bytes) = fs::read(best_path) {
                let encoded = base64_encode(&bytes);
                return Some(format!("data:image/png;base64,{}", encoded));
            }
        }
    }

    None
}

fn cache_icon(path: String, data_url: String) {
    let mut guard = ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cache) = guard.as_mut() {
        cache.insert(path, data_url);
    }
}

pub fn base64_encode(input: &[u8]) -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity((input.len() + 2) / 3 * 4);

    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };

        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);

        result.push(CHARSET[((n >> 18) & 63) as usize] as char);
        result.push(CHARSET[((n >> 12) & 63) as usize] as char);

        if chunk.len() > 1 {
            result.push(CHARSET[((n >> 6) & 63) as usize] as char);
        } else {
            result.push('=');
        }

        if chunk.len() > 2 {
            result.push(CHARSET[(n & 63) as usize] as char);
        } else {
            result.push('=');
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_icon_target_quoted_and_index() {
        let (p1, i1) = parse_icon_target(r#""C:\Program Files\Demo App\demo.exe",-101"#);
        assert_eq!(p1, r#"C:\Program Files\Demo App\demo.exe"#);
        assert_eq!(i1, -101);

        let (p2, i2) = parse_icon_target(r#"C:\Apps\tool.exe,2"#);
        assert_eq!(p2, r#"C:\Apps\tool.exe"#);
        assert_eq!(i2, 2);
    }
}
