use super::*;
use raw_window_handle::*;
struct Native(HWND);
impl HasWindowHandle for Native {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        unsafe {
            Ok(WindowHandle::borrow_raw(RawWindowHandle::Win32(
                Win32WindowHandle::new(std::num::NonZeroIsize::new(self.0 as isize).unwrap()),
            )))
        }
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CLOSE {
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcW(h, msg, w, l)
}
pub unsafe fn create() -> (HWND, HWND, wry::WebView, std::sync::mpsc::Receiver<String>) {
    SetProcessDPIAware();
    let mut wc: WNDCLASSW = zeroed();
    wc.lpszClassName = windows_sys::w!("ReuzOverlay");
    wc.lpfnWndProc = Some(proc);
    wc.hInstance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null_mut());
    RegisterClassW(&wc);
    let height = GetSystemMetrics(SM_CYSCREEN);
    let width = 420;
    let window = |style, x, y, w, h| {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | style,
            wc.lpszClassName,
            wc.lpszClassName,
            WS_POPUP,
            x,
            y,
            w,
            h,
            null_mut(),
            null_mut(),
            wc.hInstance,
            null_mut(),
        )
    };
    let h = window(0, 0, 0, width, height);
    let hud = window(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
        GetSystemMetrics(SM_CXSCREEN) - 430,
        16,
        414,
        134,
    );
    SetLayeredWindowAttributes(hud, 0, 230, LWA_ALPHA);
    for hwnd in [h, hud] {
        SetWindowDisplayAffinity(hwnd, 0x11);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let web = wry::WebViewBuilder::new()
        .with_html(include_str!("panel.html"))
        .with_bounds(wry::Rect {
            position: wry::dpi::PhysicalPosition::new(0, 0).into(),
            size: wry::dpi::PhysicalSize::new(width as u32, height as u32).into(),
        })
        .with_ipc_handler(move |req| {
            let _ = tx.send(req.body().clone());
        })
        .build_as_child(&Native(h))
        .expect("WebView2");
    (h, hud, web, rx)
}
pub unsafe fn paint(h: HWND, summary: &str) {
    let dc = GetDC(h);
    let d = CreateCompatibleDC(dc);
    let bm = CreateCompatibleBitmap(dc, 414, 134);
    let old = SelectObject(d, bm);
    let brush = CreateSolidBrush(0x151515);
    FillRect(
        d,
        &RECT {
            left: 0,
            top: 0,
            right: 414,
            bottom: 134,
        },
        brush,
    );
    DeleteObject(brush);
    SetBkMode(d, TRANSPARENT as i32);
    let font = CreateFontW(
        -16,
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        windows_sys::w!("Segoe UI"),
    );
    let prev = SelectObject(d, font);
    for (i, line) in summary.lines().enumerate() {
        SetTextColor(d, if i == 0 { 0x47e9a1 } else { 0xffffff });
        let t: Vec<_> = line.encode_utf16().collect();
        TextOutW(d, 14, 7 + 24 * i as i32, t.as_ptr(), t.len() as i32);
    }
    BitBlt(dc, 0, 0, 414, 134, d, 0, 0, SRCCOPY);
    SelectObject(d, prev);
    DeleteObject(font);
    SelectObject(d, old);
    DeleteObject(bm);
    DeleteDC(d);
    ReleaseDC(h, dc);
}
