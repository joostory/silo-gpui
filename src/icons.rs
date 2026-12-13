use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// Caches extracted native macOS app icons as PNG files in `/tmp/silo-gpui-icons`.
pub struct IconCache {
    cache_dir: PathBuf,
    entries: HashMap<PathBuf, Option<PathBuf>>,
}

impl IconCache {
    pub fn new() -> Self {
        let cache_dir = std::env::temp_dir().join("silo-gpui-icons");
        let _ = std::fs::create_dir_all(&cache_dir);
        Self {
            cache_dir,
            entries: HashMap::new(),
        }
    }

    pub fn get_app_icon(&mut self, app_path: &Path) -> Option<PathBuf> {
        if let Some(cached) = self.entries.get(app_path) {
            return cached.clone();
        }

        let mut hasher = DefaultHasher::new();
        app_path.hash(&mut hasher);
        let hash = hasher.finish();
        let png_path = self.cache_dir.join(format!("{hash:016x}.png"));

        if png_path.exists() {
            self.entries
                .insert(app_path.to_path_buf(), Some(png_path.clone()));
            return Some(png_path);
        }

        let result = extract_macos_icon_png(app_path, &png_path).then_some(png_path);
        self.entries.insert(app_path.to_path_buf(), result.clone());
        result
    }
}

#[cfg(target_os = "macos")]
fn extract_macos_icon_png(file_path: &Path, out_png: &Path) -> bool {
    use objc2::rc::autoreleasepool;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{Encode, Encoding, msg_send};
    use std::ffi::CString;
    use std::os::raw::c_char;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSSize {
        width: f64,
        height: f64,
    }
    unsafe impl Encode for NSSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSPoint {
        x: f64,
        y: f64,
    }
    unsafe impl Encode for NSPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSRect {
        origin: NSPoint,
        size: NSSize,
    }
    unsafe impl Encode for NSRect {
        const ENCODING: Encoding =
            Encoding::Struct("CGRect", &[NSPoint::ENCODING, NSSize::ENCODING]);
    }

    let Some(path_str) = file_path.to_str() else {
        return false;
    };
    let Ok(c_path) = CString::new(path_str) else {
        return false;
    };

    autoreleasepool(|_| unsafe {
        let Some(ns_string_cls) = AnyClass::get(c"NSString") else {
            return false;
        };
        let ns_path: *mut AnyObject =
            msg_send![ns_string_cls, stringWithUTF8String: c_path.as_ptr() as *const c_char];
        if ns_path.is_null() {
            return false;
        }

        let Some(ws_cls) = AnyClass::get(c"NSWorkspace") else {
            return false;
        };
        let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
        if ws.is_null() {
            return false;
        }

        let icon: *mut AnyObject = msg_send![ws, iconForFile: ns_path];
        if icon.is_null() {
            return false;
        }

        // Render icon into a crisp 64x64 RGBA bitmap (2x Retina for 17-32px display)
        let target_px: isize = 64;
        let Some(rep_cls) = AnyClass::get(c"NSBitmapImageRep") else {
            return false;
        };
        let color_space_c = c"NSCalibratedRGBColorSpace";
        let color_space: *mut AnyObject =
            msg_send![ns_string_cls, stringWithUTF8String: color_space_c.as_ptr()];

        let rep_alloc: *mut AnyObject = msg_send![rep_cls, alloc];
        let rep: *mut AnyObject = msg_send![
            rep_alloc,
            initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(),
            pixelsWide: target_px,
            pixelsHigh: target_px,
            bitsPerSample: 8isize,
            samplesPerPixel: 4isize,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: color_space,
            bytesPerRow: 0isize,
            bitsPerPixel: 0isize
        ];
        if rep.is_null() {
            return false;
        }

        let Some(ctx_cls) = AnyClass::get(c"NSGraphicsContext") else {
            let _: () = msg_send![rep, release];
            return false;
        };
        let gfx_ctx: *mut AnyObject = msg_send![ctx_cls, graphicsContextWithBitmapImageRep: rep];
        if gfx_ctx.is_null() {
            let _: () = msg_send![rep, release];
            return false;
        }

        let _: () = msg_send![ctx_cls, saveGraphicsState];
        let _: () = msg_send![ctx_cls, setCurrentContext: gfx_ctx];
        // NSImageInterpolationHigh = 3
        let _: () = msg_send![gfx_ctx, setImageInterpolation: 3usize];

        let dst_rect = NSRect {
            origin: NSPoint { x: 0.0, y: 0.0 },
            size: NSSize {
                width: target_px as f64,
                height: target_px as f64,
            },
        };
        let zero_rect = NSRect {
            origin: NSPoint { x: 0.0, y: 0.0 },
            size: NSSize {
                width: 0.0,
                height: 0.0,
            },
        };
        // NSCompositingOperationSourceOver = 2
        let _: () = msg_send![
            icon,
            drawInRect: dst_rect,
            fromRect: zero_rect,
            operation: 2usize,
            fraction: 1.0f64
        ];
        let _: () = msg_send![ctx_cls, restoreGraphicsState];

        // NSBitmapImageFileTypePNG = 4
        let Some(dict_cls) = AnyClass::get(c"NSDictionary") else {
            let _: () = msg_send![rep, release];
            return false;
        };
        let empty_dict: *mut AnyObject = msg_send![dict_cls, dictionary];
        let png_data: *mut AnyObject =
            msg_send![rep, representationUsingType: 4usize, properties: empty_dict];
        let _: () = msg_send![rep, release];

        if png_data.is_null() {
            return false;
        }

        let len: usize = msg_send![png_data, length];
        let bytes_ptr: *const std::ffi::c_void = msg_send![png_data, bytes];
        if len == 0 || bytes_ptr.is_null() {
            return false;
        }

        let slice = std::slice::from_raw_parts(bytes_ptr as *const u8, len);
        std::fs::write(out_png, slice).is_ok()
    })
}

#[cfg(not(target_os = "macos"))]
fn extract_macos_icon_png(_file_path: &Path, _out_png: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn test_extract_system_app_icon() {
        let app_path = Path::new("/System/Applications/Calculator.app");
        if !app_path.exists() {
            return;
        }
        let mut cache = IconCache::new();
        let png = cache.get_app_icon(app_path);
        assert!(png.is_some(), "expected PNG icon for Calculator.app");
        let bytes = std::fs::read(png.unwrap()).unwrap();
        assert!(bytes.len() > 100);
        assert_eq!(&bytes[..4], b"\x89PNG");
    }
}
