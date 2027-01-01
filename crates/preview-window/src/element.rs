//! What a text is made of ([`Outline`]), each as something of its own for a screen reader: it goes from one heading, item,
//! cell or link to another, and hears what that is and where in the text.

use std::sync::{Arc, Weak};
use std::time::Instant;

use lang::{tr, trf};
use windows::core::{implement, IUnknown, Interface, Result, BSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::{VARIANT, VT_I4, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::*;

use crate::body::{Go, Letters};
use crate::outline::{Is, Node, Outline, Way};
use crate::pane::{told, Event};
use crate::reader::{none, on_screen, Lines};
use crate::reading::{array, gone, LONGEST};

/// So many bytes of what it is called are said. All of it is in the text.
const LONG: usize = 20_000;

/// One of them, for as long as the text is the one it is of.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IScrollItemProvider,
    ITextChildProvider,
    IInvokeProvider,
    IGridProvider,
    ITableProvider,
    IGridItemProvider,
    ITableItemProvider
)]
pub(crate) struct Element {
    of: Arc<Lines>,
    outline: Weak<dyn Outline>,
    /// Of the text among those there were.
    turn: i32,
    pub node: u64,
}

/// What it has of the text that is there now.
struct There {
    outline: Arc<dyn Outline>,
    letters: Arc<dyn Letters>,
    node: Node,
}

impl Lines {
    /// The one with that number of the text there is now.
    fn element(self: &Arc<Self>, node: u64) -> Option<Element> {
        let (outline, turn) = self.text.outline()?;
        Some(Element {
            of: self.clone(),
            outline: Arc::downgrade(&outline),
            turn,
            node,
        })
    }

    /// The first or the last one that is in no other.
    pub fn outer(self: &Arc<Self>, way: Way) -> Option<Element> {
        let (outline, _) = self.text.outline()?;
        self.element(outline.step(None, way)?)
    }

    /// The innermost one that is seen there on the screen, around that place of the text.
    pub fn element_at(self: &Arc<Self>, place: usize, (x, y): (f64, f64)) -> Option<Element> {
        let (outline, _) = self.text.outline()?;
        let mut node = outline.at(place)?;
        loop {
            let element = self.element(node)?;
            let at = element.place().ok()?;
            if (at.left..at.left + at.width).contains(&x)
                && (at.top..at.top + at.height).contains(&y)
            {
                return Some(element);
            }
            node = outline.step(Some(node), Way::Up)?;
        }
    }

    /// The innermost one that all of that part of the text is in. What ends the line of a block, or a cell, is of it as well.
    pub fn around(self: &Arc<Self>, part: &std::ops::Range<usize>) -> Option<Element> {
        let (outline, _) = self.text.outline()?;
        let mut node = outline.at(part.start)?;
        loop {
            let Node { is, at, .. } = outline.get(node)?;
            let more = usize::from(!matches!(is, Is::Link | Is::Picture));
            if at.start <= part.start && part.end <= at.end + more {
                return self.element(node);
            }
            node = outline.step(Some(node), Way::Up)?;
        }
    }

    /// Those in what is around that part of the text of which something is in the part.
    pub fn inside(self: &Arc<Self>, part: &std::ops::Range<usize>) -> Vec<Element> {
        let mut all = Vec::new();
        let Some((outline, _)) = self.text.outline().filter(|_| !part.is_empty()) else {
            return all;
        };
        let around = self.around(part).map(|element| element.node);
        // From the one it begins in on, if it does not begin before all of them.
        let mut now = outline.at(part.start);
        while let Some(node) = now.filter(|node| Some(*node) != around) {
            let up = outline.step(Some(node), Way::Up);
            if up == around {
                break;
            }
            now = up;
        }
        if now == around {
            now = outline.step(around, Way::First);
        }
        let since = Instant::now();
        while let Some(node) = now.filter(|_| since.elapsed() < LONGEST) {
            let Some(at) = outline.get(node).map(|node| node.at) else {
                break;
            };
            if at.start >= part.end {
                break;
            }
            if at.end > part.start {
                all.extend(self.element(node));
            }
            now = outline.step(Some(node), Way::Next);
        }
        all
    }
}

impl Lines {
    /// Tells whoever follows the keys that they are at that link now.
    pub fn at_link(self: &Arc<Self>, at: &std::ops::Range<usize>) {
        // SAFETY: only tells.
        unsafe {
            if !UiaClientsAreListening().as_bool() || !self.has_focus() {
                return;
            }
            if let Some(link) = self.around(at) {
                let link = IRawElementProviderSimple::from(link);
                let _ = UiaRaiseAutomationEvent(&link, UIA_AutomationFocusChangedEventId);
            }
        }
    }
}

impl Element {
    fn get(&self) -> Result<There> {
        let (outline, turn) = self.of.text.outline().ok_or_else(gone)?;
        let letters = self.of.text.letters().ok_or_else(gone)?;
        let node = outline.get(self.node).filter(|_| turn == self.turn);
        Ok(There {
            outline,
            letters,
            node: node.ok_or_else(gone)?,
        })
    }

    fn with(&self, node: u64) -> Element {
        Element {
            of: self.of.clone(),
            outline: self.outline.clone(),
            turn: self.turn,
            node,
        }
    }

    /// The part of the text it is, if that is the one there is now and the element of this window.
    pub fn part(&self, of: &Weak<Lines>) -> Result<std::ops::Range<usize>> {
        if !std::ptr::eq(of.as_ptr(), Arc::as_ptr(&self.of)) {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        Ok(self.get()?.node.at)
    }

    /// Where it is seen on the screen: around all that is seen of its text.
    fn place(&self) -> Result<UiaRect> {
        let at = self.get()?.node.at;
        let around = self.of.text.places(at).into_iter().reduce(|a, b| RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        });
        Ok(around.map_or_else(UiaRect::default, |at| on_screen(self.of.window, at)))
    }

    /// Whether something of it is seen, up and down as well as to the side.
    fn is_seen(&self, at: &std::ops::Range<usize>) -> bool {
        if at.is_empty() {
            // A line has no letters, and is seen all the same.
            let seen = self.of.text.seen().unwrap_or_default();
            return seen.start <= at.start && at.end <= seen.end;
        }
        !self.of.text.places(at.clone()).is_empty()
    }

    /// The cell of the table it is, or that it is a cell of, and that with its row and column.
    fn cell(&self) -> Result<(There, u32, u32)> {
        let there = self.get()?;
        match there.node.is {
            Is::Cell { row, column, .. } => Ok((there, row, column)),
            _ => none(),
        }
    }

    fn table(&self) -> Result<(There, u32, u32)> {
        let there = self.get()?;
        match there.node.is {
            Is::Table { rows, columns } => Ok((there, rows, columns)),
            _ => none(),
        }
    }

    fn list(&self, nodes: impl Iterator<Item = u64>) -> Result<*mut SAFEARRAY> {
        let all: Vec<IUnknown> = nodes
            .map(|node| IRawElementProviderSimple::from(self.with(node)).cast())
            .collect::<Result<_>>()?;
        array(VT_UNKNOWN, all.iter().map(|one| one.as_raw().cast_const()))
    }
}

fn is_done(done: bool) -> &'static str {
    if done {
        tr!("已完成", "Completed")
    } else {
        tr!("未完成", "Not completed")
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, what: UIA_PATTERN_ID) -> Result<IUnknown> {
        let is = self.get()?.node.is;
        let has = if what == UIA_GridPatternId || what == UIA_TablePatternId {
            matches!(is, Is::Table { .. })
        } else if what == UIA_GridItemPatternId || what == UIA_TableItemPatternId {
            matches!(is, Is::Cell { .. })
        } else if what == UIA_InvokePatternId {
            is == Is::Link
        } else {
            what == UIA_ScrollItemPatternId || what == UIA_TextChildPatternId
        };
        if !has {
            return none();
        }
        IRawElementProviderSimple::from(self.with(self.node)).cast()
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let there = self.get()?;
        let Node { is, at, name } = there.node;
        Ok(if what == UIA_NamePropertyId {
            let says = there.letters.text(name, LONG);
            BSTR::from(match is {
                Is::Picture if says.is_empty() => {
                    tr!("没有说明的图片", "Image without a description").into()
                }
                Is::Item {
                    is_done: Some(done),
                    ..
                } => trf!("{}，{says}", "{}, {says}", is_done(done)),
                _ => says,
            })
            .into()
        } else if what == UIA_ControlTypePropertyId {
            match is {
                Is::Text | Is::Heading(_) | Is::Source(_) => UIA_TextControlTypeId,
                Is::Quote => UIA_GroupControlTypeId,
                Is::List { .. } => UIA_ListControlTypeId,
                Is::Item { .. } => UIA_ListItemControlTypeId,
                Is::Table { .. } => UIA_TableControlTypeId,
                Is::Row | Is::Cell { is_head: false, .. } => UIA_DataItemControlTypeId,
                Is::Cell { .. } => UIA_HeaderItemControlTypeId,
                Is::Rule => UIA_SeparatorControlTypeId,
                Is::Link => UIA_HyperlinkControlTypeId,
                Is::Picture => UIA_ImageControlTypeId,
            }
            .0
            .into()
        } else if what == UIA_LocalizedControlTypePropertyId {
            // Windows has a word for what it has a type for.
            match is {
                Is::Source(what) => BSTR::from(what).into(),
                Is::Quote => BSTR::from(tr!("引用", "quote")).into(),
                _ => VARIANT::default(),
            }
        } else if what == UIA_HeadingLevelPropertyId {
            match is {
                Is::Heading(level) => (HeadingLevel1.0 + i32::from(level) - 1).into(),
                _ => HeadingLevel_None.0.into(),
            }
        } else if what == UIA_LevelPropertyId {
            match is {
                Is::Heading(level) => i32::from(level).into(),
                Is::Item { deep, .. } => (deep as i32).into(),
                _ => VARIANT::default(),
            }
        } else if what == UIA_PositionInSetPropertyId {
            match is {
                Is::Item { nth, .. } => (nth as i32).into(),
                _ => VARIANT::default(),
            }
        } else if what == UIA_SizeOfSetPropertyId {
            match is {
                Is::Item { of, .. } => (of as i32).into(),
                _ => VARIANT::default(),
            }
        } else if what == UIA_ItemStatusPropertyId {
            match is {
                Is::Item {
                    is_done: Some(done),
                    ..
                } => BSTR::from(is_done(done)).into(),
                _ => VARIANT::default(),
            }
        } else if what == UIA_IsControlElementPropertyId || what == UIA_IsContentElementPropertyId {
            true.into()
        } else if what == UIA_IsKeyboardFocusablePropertyId {
            (is == Is::Link).into()
        } else if what == UIA_HasKeyboardFocusPropertyId {
            let is_it = is == Is::Link && self.of.text.link() == Some(at);
            (is_it && self.of.has_focus()).into()
        } else if what == UIA_HelpTextPropertyId {
            let leads = there.outline.leads(self.node);
            leads.map_or_else(VARIANT::default, |to| BSTR::from(to).into())
        } else if what == UIA_IsOffscreenPropertyId {
            (!self.is_seen(&at)).into()
        } else {
            VARIANT::default()
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, way: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let there = self.get()?;
        let to = if way == NavigateDirection_Parent {
            Way::Up
        } else if way == NavigateDirection_NextSibling {
            Way::Next
        } else if way == NavigateDirection_PreviousSibling {
            Way::Back
        } else if way == NavigateDirection_FirstChild {
            Way::First
        } else {
            Way::Last
        };
        match there.outline.step(Some(self.node), to) {
            Some(node) => Ok(self.with(node).into()),
            None if to == Way::Up => Ok(self.of.root()),
            None => none(),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let (high, low) = ((self.node >> 32) as i32, self.node as i32);
        let id = [UiaAppendRuntimeId as i32, self.turn, high, low];
        array(VT_I4, id.iter().map(|part| std::ptr::from_ref(part).cast()))
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        self.place()
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        none()
    }

    fn SetFocus(&self) -> Result<()> {
        let Node { is, at, .. } = self.get()?.node;
        if is == Is::Link {
            told(Event::Go(self.of.text.id, at, Go::Focus));
        }
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        self.of.root().cast()
    }
}

impl IScrollItemProvider_Impl for Element_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        let at = self.get()?.node.at;
        let seen = self.of.text.seen().unwrap_or_default();
        // What is seen stays where it is.
        if at.start < seen.start || at.end > seen.end || !self.is_seen(&at) {
            told(Event::Go(self.of.text.id, at, Go::Top));
        }
        Ok(())
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        let Node { is, at, .. } = self.get()?.node;
        if is != Is::Link {
            return none();
        }
        told(Event::Go(self.of.text.id, at, Go::Follow));
        Ok(())
    }
}

impl ITextChildProvider_Impl for Element_Impl {
    fn TextContainer(&self) -> Result<IRawElementProviderSimple> {
        self.get()?;
        self.of.root().cast()
    }

    fn TextRange(&self) -> Result<ITextRangeProvider> {
        let at = self.get()?.node.at;
        self.of.text.part(|_| at)
    }
}

impl IGridProvider_Impl for Element_Impl {
    fn GetItem(&self, row: i32, column: i32) -> Result<IRawElementProviderSimple> {
        let (there, ..) = self.table()?;
        let cell = u32::try_from(row).ok().zip(u32::try_from(column).ok());
        let cell = cell.and_then(|(row, column)| there.outline.cell(self.node, row, column));
        let node = cell
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG))?;
        Ok(self.with(node).into())
    }

    fn RowCount(&self) -> Result<i32> {
        self.table().map(|(_, rows, _)| rows as i32)
    }

    fn ColumnCount(&self) -> Result<i32> {
        self.table().map(|(_, _, columns)| columns as i32)
    }
}

impl ITableProvider_Impl for Element_Impl {
    fn GetRowHeaders(&self) -> Result<*mut SAFEARRAY> {
        self.table()?;
        self.list(std::iter::empty())
    }

    fn GetColumnHeaders(&self) -> Result<*mut SAFEARRAY> {
        let (there, _, columns) = self.table()?;
        self.list((0..columns).filter_map(|column| there.outline.cell(self.node, 0, column)))
    }

    fn RowOrColumnMajor(&self) -> Result<RowOrColumnMajor> {
        Ok(RowOrColumnMajor_RowMajor)
    }
}

impl Element {
    /// The table this is a cell of.
    fn of_table(&self, there: &There) -> Result<u64> {
        let row = there.outline.step(Some(self.node), Way::Up);
        let table = row.and_then(|row| there.outline.step(Some(row), Way::Up));
        table.ok_or_else(gone)
    }
}

impl IGridItemProvider_Impl for Element_Impl {
    fn Row(&self) -> Result<i32> {
        self.cell().map(|(_, row, _)| row as i32)
    }

    fn Column(&self) -> Result<i32> {
        self.cell().map(|(_, _, column)| column as i32)
    }

    fn RowSpan(&self) -> Result<i32> {
        self.cell().map(|_| 1)
    }

    fn ColumnSpan(&self) -> Result<i32> {
        self.cell().map(|_| 1)
    }

    fn ContainingGrid(&self) -> Result<IRawElementProviderSimple> {
        let (there, ..) = self.cell()?;
        Ok(self.with(self.of_table(&there)?).into())
    }
}

impl ITableItemProvider_Impl for Element_Impl {
    fn GetRowHeaderItems(&self) -> Result<*mut SAFEARRAY> {
        self.cell()?;
        self.list(std::iter::empty())
    }

    fn GetColumnHeaderItems(&self) -> Result<*mut SAFEARRAY> {
        let (there, _, column) = self.cell()?;
        let table = self.of_table(&there)?;
        self.list(there.outline.cell(table, 0, column).into_iter())
    }
}
