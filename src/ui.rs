//! Direct2D drawing. Software rendering: the UI is nearly static, and this avoids loading the GPU driver.
use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;

pub const BG: u32 = 0x06282d;
pub const TEXT: u32 = 0xe6f6f4;
pub const MUTED: u32 = 0x9cc4c4;
pub const ACCENT: u32 = 0xf2ff3d;
pub const CELL: u32 = 0x0e3d44;
pub const CELL_HOT: u32 = 0x165862;
pub const OFF: u32 = 0x14444a;
pub const LINE: u32 = 0x2b7780;

#[derive(Clone, Copy, PartialEq)]
pub enum Al { L, R, C }

pub struct Gfx { d2d: ID2D1Factory, dw: IDWriteFactory5, fonts: IDWriteFontCollection1 }
pub struct Canvas<'a> { g: &'a Gfx, rt: &'a ID2D1HwndRenderTarget }

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F { D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h } }
fn color(c: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: (c >> 16 & 255) as f32 / 255.0, g: (c >> 8 & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0, a: 1.0 }
}

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let loader = dw.CreateInMemoryFontFileLoader()?;
            dw.RegisterFontFileLoader(&loader)?;
            let set = dw.CreateFontSetBuilder()?;
            for f in [&include_bytes!("../assets/ChakraPetch-Regular.ttf")[..], &include_bytes!("../assets/ChakraPetch-SemiBold.ttf")[..], &include_bytes!("../assets/ChakraPetch-Bold.ttf")[..]] {
                let file = loader.CreateInMemoryFontFileReference(&dw, f.as_ptr() as _, f.len() as u32, None)?;
                set.AddFontFile(&file)?;
            }
            let fonts = dw.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?;
            Ok(Self { d2d, dw, fonts })
        }
    }
    pub fn target(&self, hwnd: *mut core::ffi::c_void, w: u32, h: u32, scale: f32) -> Result<ID2D1HwndRenderTarget> {
        unsafe {
            let p = D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, dpiX: 96.0 * scale, dpiY: 96.0 * scale, ..Default::default() };
            let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: HWND(hwnd), pixelSize: D2D_SIZE_U { width: w, height: h }, presentOptions: D2D1_PRESENT_OPTIONS_NONE };
            self.d2d.CreateHwndRenderTarget(&p, &hp)
        }
    }
    /// Draws a frame. False means the render target must be recreated.
    pub fn frame(&self, rt: &ID2D1HwndRenderTarget, f: impl FnOnce(&Canvas)) -> bool {
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&color(BG)));
            f(&Canvas { g: self, rt });
            rt.EndDraw(None, None).is_ok()
        }
    }
}

impl Canvas<'_> {
    fn brush(&self, c: u32) -> Option<ID2D1SolidColorBrush> { unsafe { self.rt.CreateSolidColorBrush(&color(c), None).ok() } }
    pub fn fill(&self, r: D2D_RECT_F, radius: f32, c: u32) {
        if let Some(b) = self.brush(c) { unsafe { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b); } }
    }
    pub fn stroke(&self, r: D2D_RECT_F, radius: f32, c: u32, w: f32) {
        if let Some(b) = self.brush(c) { unsafe { self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b, w, None); } }
    }
    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, c: u32, w: f32) {
        if let Some(b) = self.brush(c) { unsafe { self.rt.DrawLine(D2D_POINT_2F { x: x1, y: y1 }, D2D_POINT_2F { x: x2, y: y2 }, &b, w, None); } }
    }
    /// Text centred vertically inside `r`; `spacing` adjusts letter spacing.
    pub fn text(&self, s: &str, r: D2D_RECT_F, size: f32, weight: i32, c: u32, al: Al, spacing: f32) {
        let _ = (|| -> Result<()> {
            unsafe {
                let f = self.g.dw.CreateTextFormat(w!("Chakra Petch"), &self.g.fonts.cast::<IDWriteFontCollection>()?, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-US"))?;
                f.SetTextAlignment(match al { Al::L => DWRITE_TEXT_ALIGNMENT_LEADING, Al::R => DWRITE_TEXT_ALIGNMENT_TRAILING, Al::C => DWRITE_TEXT_ALIGNMENT_CENTER })?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let t = HSTRING::from(s);
                let l = self.g.dw.CreateTextLayout(t.as_wide(), &f, r.right - r.left, r.bottom - r.top)?;
                if spacing != 0.0 { l.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, spacing, 0.0, DWRITE_TEXT_RANGE { startPosition: 0, length: t.len() as u32 })?; }
                if let Some(b) = self.brush(c) { self.rt.DrawTextLayout(D2D_POINT_2F { x: r.left, y: r.top }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP); }
            }
            Ok(())
        })();
    }
}
pub fn hit(r: &D2D_RECT_F, x: f32, y: f32) -> bool { x >= r.left && x < r.right && y >= r.top && y < r.bottom }
