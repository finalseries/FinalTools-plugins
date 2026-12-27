//! A text for a screen reader: it goes through it by characters, words and lines, and hears what is selected. What it has of a
//! text does not keep that: once there is another one, whatever it still has says so.

use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use windows::core::{implement, IUnknown, Interface, Ref, Result, BOOL, BSTR, HRESULT};
use windows::Win32::Foundation::{E_INVALIDARG, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARENUM, VARIANT, VT_R8, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::*;

use crate::body::{Go, Letters, Unit};
use crate::desk::Id;
use crate::pane::{told, with_content, Event};
use crate::system::window;

/// What there is of the text of a content now.
pub(crate) struct Now {
    pub letters: Weak<dyn Letters>,
    pub picked: Range<usize>,
    pub seen: Range<usize>,
}

/// All of it is asked for on the thread of the window.
pub(crate) struct Reading {
    pub id: Id,
    pub window: isize,
    now: Mutex<Option<Now>>,
}

/// What is to be told of what is new.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum News {
    Nothing,
    Picked,
    Text,
}

/// A client may ask for a move by as many as there are. The window does not wait for longer than this.
const LONGEST: Duration = Duration::from_millis(200);

fn gone() -> windows::core::Error {
    HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into()
}

impl Reading {
    pub fn new(id: Id, window: isize) -> Reading {
        Reading {
            id,
            window,
            now: Mutex::default(),
        }
    }

    fn now(&self) -> MutexGuard<'_, Option<Now>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_text(&self) -> bool {
        self.now().is_some()
    }

    pub fn set(&self, new: Option<Now>) -> News {
        let mut now = self.now();
        let news = match (&*now, &new) {
            (None, None) => News::Nothing,
            (Some(a), Some(b)) if a.letters.ptr_eq(&b.letters) => {
                if a.picked == b.picked {
                    News::Nothing
                } else {
                    News::Picked
                }
            }
            _ => News::Text,
        };
        *now = new;
        news
    }

    fn part(self: &Arc<Self>, at: impl FnOnce(&Now) -> Range<usize>) -> Result<ITextRangeProvider> {
        let now = self.now();
        let now = now.as_ref().ok_or_else(gone)?;
        Ok(Part {
            of: self.clone(),
            letters: now.letters.clone(),
            at: Mutex::new(at(now)),
        }
        .into())
    }
}

/// The text of a content as a whole.
#[implement(ITextProvider)]
pub(crate) struct Whole(pub Arc<Reading>);

impl ITextProvider_Impl for Whole_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        parts(&[self.0.part(|now| now.picked.clone())?])
    }

    fn GetVisibleRanges(&self) -> Result<*mut SAFEARRAY> {
        parts(&[self.0.part(|now| now.seen.clone())?])
    }

    fn RangeFromChild(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        // It has none.
        Err(E_INVALIDARG.into())
    }

    fn RangeFromPoint(&self, point: &UiaPoint) -> Result<ITextRangeProvider> {
        let mut at = POINT {
            x: point.x as i32,
            y: point.y as i32,
        };
        // SAFETY: only asks.
        let _ = unsafe { ScreenToClient(window(self.0.window), &mut at) };
        let letters = self.0.now().as_ref().map(|now| now.letters.clone());
        let pane = with_content(window(self.0.window)).ok_or_else(gone)?;
        let at = pane.text_at(&letters.ok_or_else(gone)?, at);
        let at = at.ok_or_else(gone)?;
        self.0.part(|_| at..at)
    }

    fn DocumentRange(&self) -> Result<ITextRangeProvider> {
        self.0
            .part(|now| 0..now.letters.upgrade().map_or(0, |letters| letters.end()))
    }

    fn SupportedTextSelection(&self) -> Result<SupportedTextSelection> {
        Ok(SupportedTextSelection_Single)
    }
}

#[implement(ITextRangeProvider)]
struct Part {
    of: Arc<Reading>,
    letters: Weak<dyn Letters>,
    at: Mutex<Range<usize>>,
}

/// None for all of it.
fn unit_of(unit: TextUnit) -> Option<Unit> {
    if unit == TextUnit_Character {
        Some(Unit::Character)
    } else if unit == TextUnit_Format || unit == TextUnit_Word {
        Some(Unit::Word)
    } else if unit == TextUnit_Line || unit == TextUnit_Paragraph {
        Some(Unit::Line)
    } else {
        None
    }
}

/// The one with that place in it, or the last one.
fn around(letters: &dyn Letters, unit: TextUnit, at: usize) -> Range<usize> {
    let end = letters.end();
    match unit_of(unit) {
        Some(unit) if end > 0 => letters.unit(unit, at.min(end - 1)),
        _ => 0..end,
    }
}

/// So many units from there, and how many that were.
fn moved(letters: &dyn Letters, unit: TextUnit, mut at: usize, count: i32) -> (usize, i32) {
    let since = Instant::now();
    let mut done = 0;
    while done != count && since.elapsed() < LONGEST {
        if count > 0 {
            if at >= letters.end() {
                break;
            }
            at = around(letters, unit, at).end;
        } else {
            if at == 0 {
                break;
            }
            at = around(letters, unit, at - 1).start;
        }
        done += count.signum();
    }
    (at, done)
}

impl Part {
    fn at(&self) -> Range<usize> {
        let at = self.at.lock().unwrap_or_else(PoisonError::into_inner);
        at.clone()
    }

    fn set(&self, at: Range<usize>) {
        *self.at.lock().unwrap_or_else(PoisonError::into_inner) = at;
    }

    /// Whatever is done with it is of the text that is there now.
    fn letters(&self) -> Result<Arc<dyn Letters>> {
        let is_now = self
            .of
            .now()
            .as_ref()
            .is_some_and(|now| now.letters.ptr_eq(&self.letters));
        let letters = self.letters.upgrade().filter(|_| is_now);
        letters.ok_or_else(gone)
    }

    fn with(&self, at: Range<usize>) -> ITextRangeProvider {
        Part {
            of: self.of.clone(),
            letters: self.letters.clone(),
            at: Mutex::new(at),
        }
        .into()
    }

    /// Where another one is, of the same text, which both have to be of still.
    fn other(&self, other: Ref<ITextRangeProvider>) -> Result<Range<usize>> {
        let other = other.ok()?.cast_object_ref::<Part>()?;
        self.letters()?;
        other.letters()?;
        if other.letters.ptr_eq(&self.letters) {
            Ok(other.at())
        } else {
            Err(E_INVALIDARG.into())
        }
    }

    /// One end of it is moved, and the other one with it if it would be before that.
    fn put(&self, end: TextPatternRangeEndpoint, to: usize) {
        let at = self.at();
        self.set(if end == TextPatternRangeEndpoint_Start {
            to..at.end.max(to)
        } else {
            at.start.min(to)..to
        });
    }

    fn go(&self, how: Go) -> Result<()> {
        self.letters()?;
        told(Event::Go(self.of.id, self.at(), how));
        Ok(())
    }
}

fn end_of(at: &Range<usize>, end: TextPatternRangeEndpoint) -> usize {
    if end == TextPatternRangeEndpoint_Start {
        at.start
    } else {
        at.end
    }
}

impl ITextRangeProvider_Impl for Part_Impl {
    fn Clone(&self) -> Result<ITextRangeProvider> {
        Ok(self.with(self.at()))
    }

    fn Compare(&self, range: Ref<ITextRangeProvider>) -> Result<BOOL> {
        Ok((self.other(range)? == self.at()).into())
    }

    fn CompareEndpoints(
        &self,
        end: TextPatternRangeEndpoint,
        range: Ref<ITextRangeProvider>,
        other: TextPatternRangeEndpoint,
    ) -> Result<i32> {
        let other = end_of(&self.other(range)?, other);
        Ok(end_of(&self.at(), end).cmp(&other) as i32)
    }

    fn ExpandToEnclosingUnit(&self, unit: TextUnit) -> Result<()> {
        self.set(around(&*self.letters()?, unit, self.at().start));
        Ok(())
    }

    fn FindAttribute(
        &self,
        _: UIA_TEXTATTRIBUTE_ID,
        _: &VARIANT,
        _: BOOL,
    ) -> Result<ITextRangeProvider> {
        Err(windows::core::Error::empty())
    }

    fn FindText(&self, text: &BSTR, last: BOOL, ignore: BOOL) -> Result<ITextRangeProvider> {
        let what = String::from_utf16_lossy(text);
        let found = self
            .letters()?
            .find(&what, self.at(), last.as_bool(), !ignore.as_bool());
        found
            .map(|at| self.with(at))
            .ok_or_else(windows::core::Error::empty)
    }

    fn GetAttributeValue(&self, what: UIA_TEXTATTRIBUTE_ID) -> Result<VARIANT> {
        self.letters()?;
        if what == UIA_IsReadOnlyAttributeId {
            return Ok(true.into());
        }
        // SAFETY: only asks.
        unsafe { UiaGetReservedNotSupportedValue() }.map(VARIANT::from)
    }

    fn GetBoundingRectangles(&self) -> Result<*mut SAFEARRAY> {
        self.letters()?;
        let at = self.at();
        let mut all = Vec::new();
        // Nothing has no place.
        if let Some(pane) = with_content(window(self.of.window)).filter(|_| !at.is_empty()) {
            for place in pane.text_places(&self.letters, at) {
                let on = crate::reader::on_screen(self.of.window, place);
                all.extend([on.left, on.top, on.width, on.height]);
            }
        }
        array(VT_R8, all.iter().map(|n| std::ptr::from_ref(n).cast()))
    }

    fn GetEnclosingElement(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: only asks, of a window of this thread's.
        unsafe { UiaHostProviderFromHwnd(window(self.of.window)) }
    }

    fn GetText(&self, most: i32) -> Result<BSTR> {
        let letters = self.letters()?;
        // A unit of UTF-16 is never more than three bytes.
        let most = usize::try_from(most).unwrap_or(usize::MAX);
        let text = letters.text(self.at(), most.saturating_mul(3));
        Ok(BSTR::from(up_to(&text, most)))
    }

    fn Move(&self, unit: TextUnit, count: i32) -> Result<i32> {
        let letters = self.letters()?;
        let at = self.at();
        if at.is_empty() {
            let (to, done) = moved(&*letters, unit, at.start, count);
            self.set(to..to);
            return Ok(done);
        }
        let start = around(&*letters, unit, at.start).start;
        let (mut to, mut done) = moved(&*letters, unit, start, count);
        if done > 0 && to >= letters.end() {
            // Behind the last one there is none.
            to = around(&*letters, unit, to).start;
            done -= 1;
        }
        self.set(around(&*letters, unit, to));
        Ok(done)
    }

    fn MoveEndpointByUnit(
        &self,
        end: TextPatternRangeEndpoint,
        unit: TextUnit,
        count: i32,
    ) -> Result<i32> {
        let letters = self.letters()?;
        let (to, done) = moved(&*letters, unit, end_of(&self.at(), end), count);
        self.put(end, to);
        Ok(done)
    }

    fn MoveEndpointByRange(
        &self,
        end: TextPatternRangeEndpoint,
        range: Ref<ITextRangeProvider>,
        other: TextPatternRangeEndpoint,
    ) -> Result<()> {
        self.put(end, end_of(&self.other(range)?, other));
        Ok(())
    }

    fn Select(&self) -> Result<()> {
        self.go(Go::Select)
    }

    fn AddToSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }

    fn ScrollIntoView(&self, top: BOOL) -> Result<()> {
        self.go(if top.as_bool() { Go::Top } else { Go::Bottom })
    }

    fn GetChildren(&self) -> Result<*mut SAFEARRAY> {
        parts(&[])
    }
}

/// As much of it as is no more units of UTF-16 than that, and no half of a letter.
fn up_to(text: &str, most: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find(|(_, c)| {
        units += c.len_utf16();
        units > most
    });
    &text[..end.map_or(text.len(), |(at, _)| at)]
}

fn parts(all: &[ITextRangeProvider]) -> Result<*mut SAFEARRAY> {
    let all: Vec<IUnknown> = all.iter().map(|one| one.cast()).collect::<Result<_>>()?;
    array(VT_UNKNOWN, all.iter().map(|one| one.as_raw().cast_const()))
}

/// Whoever asked lets go of it.
pub(crate) fn array(
    of: VARENUM,
    all: impl ExactSizeIterator<Item = *const std::ffi::c_void>,
) -> Result<*mut SAFEARRAY> {
    // SAFETY: there is room for all of them, and each is copied, with a count of its own if it has one.
    unsafe {
        let array = SafeArrayCreateVector(of, 0, all.len() as u32);
        if array.is_null() {
            return Err(windows::core::Error::empty());
        }
        for (n, one) in all.enumerate() {
            if let Err(error) = SafeArrayPutElement(array, &(n as i32), one) {
                let _ = SafeArrayDestroy(array);
                return Err(error);
            }
        }
        Ok(array)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_letter_is_cut_in_two() {
        let up_to = |most| up_to("a😀中", most);
        assert_eq!(
            [0, 1, 2, 3, 4, 9].map(up_to),
            ["", "a", "a", "a😀", "a😀中", "a😀中"]
        );
    }
}
