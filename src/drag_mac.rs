use std::path::PathBuf;

/// Starts a native macOS AppKit `NSDraggingSession` carrying the given file URLs,
/// allowing the user to drop files onto Finder, Desktop, Slack, VS Code, Chrome,
/// or back onto folders inside Silo itself.
#[cfg(target_os = "macos")]
pub fn begin_file_drag(paths: &[PathBuf]) -> bool {
    use objc2::rc::autoreleasepool;
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
    use objc2::{Encode, Encoding, msg_send, sel};
    use std::ffi::CString;
    use std::os::raw::c_char;
    use std::sync::OnceLock;

    if paths.is_empty() {
        return false;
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
    struct NSSize {
        width: f64,
        height: f64,
    }
    unsafe impl Encode for NSSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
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

    // Register a tiny singleton NSDraggingSource class once.
    static DRAG_SOURCE_CLASS: OnceLock<usize> = OnceLock::new();
    let source_cls_ptr = *DRAG_SOURCE_CLASS.get_or_init(|| unsafe {
        extern "C" fn source_op_mask(
            _this: *mut AnyObject,
            _sel: Sel,
            _session: *mut AnyObject,
            _context: isize,
        ) -> usize {
            // NSDragOperationCopy (1) | NSDragOperationGeneric (4) | NSDragOperationMove (16)
            1 | 4 | 16
        }

        let superclass = AnyClass::get(c"NSObject").expect("NSObject exists");
        let mut builder = ClassBuilder::new(c"SiloDraggingSource", superclass)
            .expect("register SiloDraggingSource");
        builder.add_method(
            sel!(draggingSession:sourceOperationMaskForDraggingContext:),
            source_op_mask
                as extern "C" fn(*mut AnyObject, Sel, *mut AnyObject, isize) -> usize,
        );
        let cls = builder.register();
        (cls as *const AnyClass) as usize
    });

    autoreleasepool(|_| unsafe {
        let Some(ns_app_cls) = AnyClass::get(c"NSApplication") else {
            return false;
        };
        let ns_app: *mut AnyObject = msg_send![ns_app_cls, sharedApplication];
        if ns_app.is_null() {
            return false;
        }

        let key_window: *mut AnyObject = msg_send![ns_app, keyWindow];
        if key_window.is_null() {
            return false;
        }
        let content_view: *mut AnyObject = msg_send![key_window, contentView];
        if content_view.is_null() {
            return false;
        }

        let event: *mut AnyObject = msg_send![ns_app, currentEvent];
        if event.is_null() {
            return false;
        }

        let win_point: NSPoint = msg_send![event, locationInWindow];
        let view_point: NSPoint =
            msg_send![content_view, convertPoint: win_point, fromView: std::ptr::null_mut::<AnyObject>()];

        let (
            Some(ns_string_cls),
            Some(ns_url_cls),
            Some(ns_drag_item_cls),
            Some(ns_array_cls),
            Some(ws_cls),
        ) = (
            AnyClass::get(c"NSString"),
            AnyClass::get(c"NSURL"),
            AnyClass::get(c"NSDraggingItem"),
            AnyClass::get(c"NSMutableArray"),
            AnyClass::get(c"NSWorkspace"),
        )
        else {
            return false;
        };

        let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
        let items: *mut AnyObject = msg_send![ns_array_cls, array];

        for (i, path) in paths.iter().enumerate() {
            let Some(path_str) = path.to_str() else {
                continue;
            };
            let Ok(c_path) = CString::new(path_str) else {
                continue;
            };
            let ns_path: *mut AnyObject =
                msg_send![ns_string_cls, stringWithUTF8String: c_path.as_ptr() as *const c_char];
            if ns_path.is_null() {
                continue;
            }
            let ns_url: *mut AnyObject = msg_send![ns_url_cls, fileURLWithPath: ns_path];
            if ns_url.is_null() {
                continue;
            }

            let drag_item_alloc: *mut AnyObject = msg_send![ns_drag_item_cls, alloc];
            let drag_item: *mut AnyObject =
                msg_send![drag_item_alloc, initWithPasteboardWriter: ns_url];
            if drag_item.is_null() {
                continue;
            }

            let icon: *mut AnyObject = msg_send![ws, iconForFile: ns_path];
            let offset = (i.min(4) as f64) * 3.0;
            let frame = NSRect {
                origin: NSPoint {
                    x: view_point.x - 16.0 + offset,
                    y: view_point.y - 16.0 - offset,
                },
                size: NSSize {
                    width: 32.0,
                    height: 32.0,
                },
            };
            let _: () = msg_send![drag_item, setDraggingFrame: frame, contents: icon];
            let _: () = msg_send![items, addObject: drag_item];
            let _: () = msg_send![drag_item, release];
        }

        let count: usize = msg_send![items, count];
        if count == 0 {
            return false;
        }

        let source_cls = source_cls_ptr as *const AnyClass;
        let source_alloc: *mut AnyObject = msg_send![source_cls, alloc];
        let source: *mut AnyObject = msg_send![source_alloc, init];
        let _: *mut AnyObject = msg_send![
            content_view,
            beginDraggingSessionWithItems: items,
            event: event,
            source: source
        ];
        // Note: AppKit retains `source` for the duration of the dragging session.
        let _: () = msg_send![source, release];
        true
    })
}

#[cfg(not(target_os = "macos"))]
pub fn begin_file_drag(_paths: &[PathBuf]) -> bool {
    false
}
