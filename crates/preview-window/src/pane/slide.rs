//! What can be slid of the content's own ([`crate::body::Slider`]), each a window of its own. Not the one Windows has: that one
//! tells a screen reader of each place it is at, which is news only if the person has moved it.

use windows::core::{implement, IUnknown, IUnknownImpl, Interface, BSTR};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;

use super::*;
use crate::body::{Slide, Slider, SLIDERS};

pub(super) const SLIDE: PCWSTR = w!("FinalTools.Preview.Slide");

/// In units: how thick its line is, half of what is held of it, and how much of that is around its middle.
const LINE: i32 = 4;
const KNOB: i32 = 8;
const RING: i32 = 3;

#[derive(Default)]
pub(super) struct Slides {
    pub windows: Cell<[HWND; SLIDERS]>,
    /// Those the content has now.
    pub now: RefCell<Vec<Slider>>,
}

impl Pane {
    /// Those the content has now. Whether something else around them has to be drawn for that.
    pub(super) fn renew_slides(&self) -> bool {
        let sliders = self.with_body(|body| body.sliders()).unwrap_or_default();
        let before = std::mem::replace(&mut *self.slides.now.borrow_mut(), sliders);
        let now = self.slides.now.borrow().clone();
        for (n, window) in self.slides.windows.get().into_iter().enumerate() {
            let (is, was) = (now.get(n), before.get(n));
            if is == was {
                continue;
            }
            let can = is.is_some_and(|slider| slider.can);
            // SAFETY: the windows are this thread's.
            unsafe {
                if !can && GetFocus() == window {
                    self.focus_content();
                }
                let _ = EnableWindow(window, can);
                if is.is_some() != was.is_some() {
                    let how = if is.is_some() { SW_SHOWNA } else { SW_HIDE };
                    let _ = ShowWindow(window, how);
                }
                let _ = InvalidateRect(Some(window), None, false);
                if GetFocus() == window {
                    self.redraw_status();
                }
            }
        }
        now.len() != before.len()
    }

    pub(super) fn has_slides(&self) -> bool {
        !self.slides.now.borrow().is_empty()
    }

    /// The number of the one that has the focus.
    pub fn focused_slide(&self) -> Option<usize> {
        // SAFETY: only asks.
        let focus = unsafe { GetFocus() };
        let all = self.slides.windows.get();
        all.iter().position(|window| *window == focus)
    }

    /// What is said of that one at the lower edge.
    pub(super) fn hint_of_slide(&self) -> Option<String> {
        let n = self.focused_slide()?;
        let all = self.slides.now.borrow();
        let slider = all.get(n)?;
        Some(format!("{}：{}", slider.name, slider.says))
    }

    pub(super) fn put_slides(&self, layout: &Layout, beside: i32) {
        let dpi = self.dpi.get();
        let [first, second] = self.slides.windows.get();
        let left = units(4 + place::OWN + 2, dpi);
        put(
            first,
            Rect {
                x: left,
                w: (layout.slide.w - left - units(4, dpi)).max(0),
                // Below the line that is there.
                y: layout.slide.y + 1,
                h: (layout.slide.h - 1).max(0),
            },
        );
        let w = units(place::SHORT, dpi);
        put(
            second,
            Rect {
                x: beside - w,
                w,
                y: layout.own.y + 1,
                h: (layout.own.h - 1).max(0),
            },
        );
    }

    pub(super) fn end_slides(&self) {
        self.slides.now.take();
        for window in self.slides.windows.get() {
            // SAFETY: as Windows wants to be told of it.
            unsafe { UiaReturnRawElementProvider(window, WPARAM(0), LPARAM(0), None) };
        }
    }

    /// From where to where the middle of what is held goes, in dots.
    fn way_of_slide(&self, at: Rect) -> (i32, i32) {
        let edge = units(KNOB + 2, self.dpi.get());
        (edge, (at.w - edge).max(edge + 1))
    }

    fn draw_slide(&self, n: usize, window: HWND, to: HDC) {
        let (look, dpi) = (self.look.get(), self.dpi.get());
        let all = self.slides.now.borrow();
        let Some(slider) = all.get(n) else {
            return;
        };
        let mut inside = RECT::default();
        // SAFETY: only asks.
        let focused = unsafe {
            let _ = GetClientRect(window, &mut inside);
            self.keyboard.get() && GetFocus() == window
        };
        let at = system::rect(inside);
        let (from, end) = self.way_of_slide(at);
        let part = f64::from(slider.at.min(slider.most)) / f64::from(slider.most.max(1));
        let middle = from + (f64::from(end - from) * part).round() as i32;
        let high = units(LINE, dpi);
        let line = |x, w, with, dc| {
            let y = (at.h - high) / 2;
            fill(dc, to_rect(Rect { x, y, w, h: high }), with);
        };
        paint(to, at, look.back, |dc| {
            line(from, end - from, look.line, dc);
            if slider.can {
                line(from, middle - from, look.on, dc);
                let whole = units(KNOB, dpi);
                let y = f64::from(at.h) / 2.0;
                disc(dc, (f64::from(middle), y), whole, look.on);
                let inner = if look.contrast { look.back } else { WHITE };
                disc(dc, (f64::from(middle), y), whole - units(RING, dpi), inner);
            }
            if focused {
                frame(dc, at, units(2, dpi), look.mark);
            }
        });
    }

    /// The mouse holds it there.
    fn hold_slide(&self, n: usize, window: HWND, x: i32) {
        let most = self.slides.now.borrow().get(n).map_or(0, |s| s.most);
        let mut inside = RECT::default();
        // SAFETY: only asks.
        let _ = unsafe { GetClientRect(window, &mut inside) };
        let (from, end) = self.way_of_slide(system::rect(inside));
        let part = f64::from(x.clamp(from, end) - from) / f64::from(end - from);
        let to = (f64::from(most) * part).round() as u32;
        told(Event::Slid(self.id, n, Slide::Hold(to)));
    }
}

const WHITE: Color = Color(255, 255, 255);

/// A round spot, with an edge as smooth as the dots allow: nothing Windows draws here by itself is.
fn disc(dc: HDC, (x, y): (f64, f64), radius: i32, with: Color) {
    let radius = f64::from(radius);
    let range = |middle: f64| (middle - radius - 1.0) as i32..(middle + radius + 2.0) as i32;
    for row in range(y) {
        for column in range(x) {
            let far = (f64::from(column) + 0.5 - x).hypot(f64::from(row) + 0.5 - y);
            let part = (radius + 0.5 - far).clamp(0.0, 1.0);
            if part == 0.0 {
                continue;
            }
            // SAFETY: the context is that of what is being drawn.
            unsafe {
                let under = GetPixel(dc, column, row).0;
                let mix = |to: u8, under: u32| {
                    (f64::from(to) * part + f64::from(under & 0xFF) * (1.0 - part)).round() as u8
                };
                let is = Color(
                    mix(with.0, under),
                    mix(with.1, under >> 8),
                    mix(with.2, under >> 16),
                );
                SetPixel(dc, column, row, reference(is));
            }
        }
    }
}

pub(super) extern "system" fn slide_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    const DONE: LRESULT = LRESULT(0);
    // SAFETY: the window it is in is of `CLASS`.
    unsafe {
        let pane = GetParent(window).ok().and_then(|parent| of(parent));
        let place = |pane: &Pane| pane.slides.windows.get().iter().position(|h| *h == window);
        let Some((pane, n)) = pane.and_then(|pane| place(&pane).map(|n| (pane, n))) else {
            return DefWindowProcW(window, message, w, l);
        };
        match message {
            WM_GETOBJECT if l.0 as i32 == UiaRootObjectId => {
                let knob: IRawElementProviderSimple = Knob(window.0 as isize, n).into();
                UiaReturnRawElementProvider(window, w, l, &knob)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut how = PAINTSTRUCT::default();
                let to = BeginPaint(window, &mut how);
                pane.draw_slide(n, window, to);
                let _ = EndPaint(window, &how);
                DONE
            }
            WM_PRINTCLIENT => {
                pane.draw_slide(n, window, HDC(w.0 as _));
                DONE
            }
            WM_LBUTTONDOWN => {
                pane.keyboard.set(false);
                SetCapture(window);
                pane.hold_slide(n, window, point(l).x);
                DONE
            }
            WM_MOUSEMOVE if GetCapture() == window => {
                pane.hold_slide(n, window, point(l).x);
                DONE
            }
            WM_LBUTTONUP if GetCapture() == window => {
                // The mouse may have moved since it was last heard of.
                pane.hold_slide(n, window, point(l).x);
                let _ = ReleaseCapture();
                // As after a button: the keys are for the content.
                pane.focus_content();
                DONE
            }
            // Let go of, or taken away.
            WM_CAPTURECHANGED => {
                told(Event::Slid(pane.id, n, Slide::Let));
                DONE
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let _ = InvalidateRect(Some(window), None, false);
                pane.redraw_status();
                DONE
            }
            _ => DefWindowProcW(window, message, w, l),
        }
    }
}

// ---- for a screen reader ----

/// The slider with this number, in that window.
#[implement(IRawElementProviderSimple, IRangeValueProvider, IValueProvider)]
struct Knob(isize, usize);

impl Knob {
    /// Asks the window, on its thread. It may be gone, or have nothing to slide by now.
    fn ask<T>(&self, how: impl FnOnce(&Pane, &Slider) -> T) -> windows::core::Result<T> {
        let gone =
            || windows::core::Error::from(windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32));
        let pane = with_content(system::window(self.0)).ok_or_else(gone)?;
        let all = pane.slides.now.try_borrow().map_err(|_| gone())?;
        let slider = all.get(self.1).ok_or_else(gone)?;
        Ok(how(&pane, slider))
    }

    fn slide(&self, to: f64) -> windows::core::Result<()> {
        let is_in = self.ask(|pane, slider| {
            let is_in = slider.can && (0.0..=f64::from(slider.most)).contains(&to);
            if is_in {
                let to = Slide::To(to.round() as u32);
                told(Event::Slid(pane.id, self.1, to));
            }
            is_in
        })?;
        is_in.then_some(()).ok_or_else(|| E_INVALIDARG.into())
    }
}

impl IRawElementProviderSimple_Impl for Knob_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<ProviderOptions> {
        Ok(ProviderOptions(
            ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0,
        ))
    }

    fn GetPatternProvider(&self, what: UIA_PATTERN_ID) -> windows::core::Result<IUnknown> {
        if what == UIA_RangeValuePatternId {
            self.to_interface::<IRangeValueProvider>().cast()
        } else if what == UIA_ValuePatternId {
            self.to_interface::<IValueProvider>().cast()
        } else {
            Err(windows::core::Error::empty())
        }
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        Ok(if what == UIA_NamePropertyId {
            BSTR::from(self.ask(|_, slider| slider.name)?).into()
        } else if what == UIA_ControlTypePropertyId {
            UIA_SliderControlTypeId.0.into()
        } else if what == UIA_IsControlElementPropertyId || what == UIA_IsContentElementPropertyId {
            true.into()
        } else if what == UIA_IsKeyboardFocusablePropertyId || what == UIA_IsEnabledPropertyId {
            self.ask(|_, slider| slider.can)?.into()
        } else if what == UIA_HasKeyboardFocusPropertyId {
            self.ask(|pane, _| pane.focused_slide() == Some(self.1))?
                .into()
        } else {
            VARIANT::default()
        })
    }

    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        // SAFETY: only asks, of a window of this thread's.
        unsafe { UiaHostProviderFromHwnd(system::window(self.0)) }
    }
}

impl IRangeValueProvider_Impl for Knob_Impl {
    fn SetValue(&self, to: f64) -> windows::core::Result<()> {
        self.slide(to)
    }

    fn Value(&self) -> windows::core::Result<f64> {
        self.ask(|_, slider| slider.at.into())
    }

    fn IsReadOnly(&self) -> windows::core::Result<windows::core::BOOL> {
        self.ask(|_, slider| (!slider.can).into())
    }

    fn Maximum(&self) -> windows::core::Result<f64> {
        self.ask(|_, slider| slider.most.into())
    }

    fn Minimum(&self) -> windows::core::Result<f64> {
        Ok(0.0)
    }

    /// No key moves it further than the others do.
    fn LargeChange(&self) -> windows::core::Result<f64> {
        Ok(f64::NAN)
    }

    fn SmallChange(&self) -> windows::core::Result<f64> {
        self.ask(|_, slider| slider.step.into())
    }
}

/// What is read is this, and not the number.
impl IValueProvider_Impl for Knob_Impl {
    fn SetValue(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Err(windows::core::HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }

    fn Value(&self) -> windows::core::Result<BSTR> {
        self.ask(|_, slider| BSTR::from(&slider.says))
    }

    fn IsReadOnly(&self) -> windows::core::Result<windows::core::BOOL> {
        Ok(true.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::Area;
    use crate::look::LIGHT;

    struct Slid(u32, bool);

    impl Body for Slid {
        fn draw(&self, _: &Painter, _: Area) {}

        fn says(&self) -> String {
            "a".into()
        }

        fn buttons(&self) -> Vec<Own> {
            let own = |name: &str| Own {
                name: name.into(),
                sign: "a",
                on: false,
            };
            vec![own("a"), own("b")]
        }

        fn sliders(&self) -> Vec<Slider> {
            let of = |name, at, can| Slider {
                name,
                at,
                most: 200,
                step: 7,
                says: format!("{at} s"),
                can,
            };
            vec![of("where", self.0, self.1), of("loud", 50, true)]
        }
    }

    fn all() -> Vec<(usize, Slide)> {
        std::iter::from_fn(next)
            .filter_map(|event| match event {
                Event::Slid(_, n, how) => Some((n, how)),
                _ => None,
            })
            .collect()
    }

    /// Nobody sees the window, and it does not take the focus.
    #[test]
    fn they_are_moved_by_the_mouse_and_by_a_screen_reader() {
        // SAFETY: once for the thread, which ends with the test.
        unsafe {
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        register().unwrap();
        let pane = Pane::new(1, LIGHT, system::screen_at((0, 0))).unwrap();
        let show = |at, can| pane.show(Text::default(), Some(Box::new(Slid(at, can))));
        show(150, true);
        let layout = pane.layout();
        let [first, second] = pane.slides.windows.get();
        let window = pane.window.get();
        let (at, short) = (rect_in(first, window), rect_in(second, window));
        // The first of the buttons is before the one, and the other is before the rest of them.
        let button = |n| rect_in(pane.button(Button::Own(n)), window);
        assert!(at.y > layout.slide.y && button(0).x + button(0).w <= at.x);
        assert!(button(0).y >= layout.slide.y && button(1).y >= layout.own.y);
        assert!(short.y > layout.own.y && short.x + short.w <= button(1).x);
        assert_eq!(layout.slide.y + layout.slide.h, layout.own.y);

        let mouse = |message, x: i32| {
            let at = LPARAM((x & 0xFFFF) as isize);
            // SAFETY: the window is this thread's.
            unsafe { SendMessageW(first, message, None, Some(at)) };
        };
        all();
        mouse(WM_LBUTTONDOWN, at.w / 2);
        mouse(WM_MOUSEMOVE, at.w + 500);
        mouse(WM_MOUSEMOVE, -500);
        // Where it is let go of counts, and not where it was seen last.
        mouse(WM_LBUTTONUP, at.w + 500);
        let held = all();
        assert!(matches!(held[0], (0, Slide::Hold(99..=101))), "{held:?}");
        let rest = [
            Slide::Hold(200),
            Slide::Hold(0),
            Slide::Hold(200),
            Slide::Let,
        ]
        .map(|how| (0, how));
        assert_eq!(held[1..], rest);
        mouse(WM_MOUSEMOVE, 5);
        assert!(all().is_empty(), "it is not held");

        let knob: IRawElementProviderSimple = Knob(first.0 as isize, 0).into();
        // SAFETY: only asks, on the thread that has the window.
        unsafe {
            let name = knob.GetPropertyValue(UIA_NamePropertyId).unwrap();
            assert_eq!(*name.Anonymous.Anonymous.Anonymous.bstrVal, "where");
            let range = knob.GetPatternProvider(UIA_RangeValuePatternId).unwrap();
            let range: IRangeValueProvider = range.cast().unwrap();
            assert_eq!(
                (range.Value().unwrap(), range.Maximum().unwrap()),
                (150.0, 200.0)
            );
            assert_eq!(range.SmallChange().unwrap(), 7.0);
            assert!(range.LargeChange().unwrap().is_nan());
            let value = knob.GetPatternProvider(UIA_ValuePatternId).unwrap();
            let value: IValueProvider = value.cast().unwrap();
            assert_eq!(value.Value().unwrap(), "150 s");
            range.SetValue(20.0).unwrap();
            assert!(range.SetValue(201.0).is_err() && range.SetValue(f64::NAN).is_err());
            assert_eq!(all(), [(0, Slide::To(20))]);

            show(150, false);
            assert!(!IsWindowEnabled(first).as_bool() && IsWindowEnabled(second).as_bool());
            assert!(range.SetValue(20.0).is_err());
            pane.show(
                Text::default(),
                Some(Box::new(crate::body::Words::default())),
            );
            assert!(range.Value().is_err() && pane.layout().slide.h == 0);
            for window in [first, second] {
                let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
                assert_eq!(style & WS_VISIBLE.0, 0);
            }
        }
        pane.end();
    }
}
