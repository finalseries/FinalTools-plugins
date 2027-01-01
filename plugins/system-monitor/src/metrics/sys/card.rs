//! What the graphics kernel of Windows has counted for a card. It is asked by the card's number, and not at all while
//! that sleeps; nothing of a card's maker is loaded (SM-REQ-332).

use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::*;

use super::super::rate::Taken;
use super::plug::{self, Card};
use super::process::Process;
use super::{lack_of, taken};
use crate::source::Lack;

/// More than any card has; a number above it is no count.
const MOST: u32 = 256;

fn number(card: &Card) -> LUID {
    LUID {
        LowPart: card.number as u32,
        HighPart: (card.number >> 32) as i32,
    }
}

fn ask(
    card: &Card,
    kind: D3DKMT_QUERYSTATISTICS_TYPE,
    process: Option<&Process>,
    part: u32,
) -> Result<D3DKMT_QUERYSTATISTICS_RESULT, NTSTATUS> {
    let mut ask = D3DKMT_QUERYSTATISTICS {
        Type: kind,
        AdapterLuid: number(card),
        hProcess: process.map_or(HANDLE::default(), Process::handle),
        // Which engine or which part of the memory. For the other questions it is not looked at.
        Anonymous: D3DKMT_QUERYSTATISTICS_0 {
            QueryNode: D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: part },
        },
        ..Default::default()
    };
    // SAFETY: the structure is whole and outlives the call, which writes the answer where the question was.
    match unsafe { D3DKMTQueryStatistics(&raw mut ask) } {
        STATUS_SUCCESS => Ok(ask.QueryResult),
        status => Err(status),
    }
}

/// How long an engine has worked, in 100 ns.
pub type Engines = Vec<(u64, Taken)>;

#[derive(Clone, Debug, Default)]
pub struct Whole {
    pub engines: Engines,
    /// In bytes.
    pub dedicated: u64,
    pub shared: u64,
    /// Of each part of the memory, whether it is borrowed from the computer's.
    pub borrowed: Vec<bool>,
}

/// What one process has of a card.
#[derive(Clone, Debug)]
pub struct Own {
    pub engines: Vec<u64>,
    pub taken: Taken,
    /// Its own and what is borrowed of the computer's, in bytes. What the engines did is known also without it.
    pub memory: Result<(u64, u64), Lack>,
}

/// What an engine is for, as its driver says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Engine {
    Draw,
    Copy,
    Encode,
    Decode,
    Other,
}

/// Whether the card is a part of the processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    BuiltIn,
    Separate,
    /// Windows does not say it, as where there is only one.
    Unsaid,
}

/// What stays the same as long as the card is there.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub kind: Kind,
    pub engines: Vec<Engine>,
    /// How much memory there is for it at most, in bytes. None if that is not said.
    pub dedicated: Option<u64>,
    pub shared: Option<u64>,
}

/// What the card says of itself, each only if it says it. A 0 is what a card gives that does not measure it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sensors {
    pub fan: Option<u32>,
    pub memory_clock: Option<u64>,
    /// In degrees Celsius.
    pub temperature: Option<f64>,
    pub hottest: Option<f64>,
    /// In hertz, of the engine that draws.
    pub clock: Option<u64>,
    pub fastest: Option<u64>,
    /// Of the most it may take, from 0 to 1.
    pub power: Option<f64>,
}

/// The card, held to put questions to its driver.
struct Opened(u32);

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: nothing else closes it.
        let _ = unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 }) };
    }
}

impl Opened {
    fn new(card: &Card) -> Result<Opened, Lack> {
        plug::power(card).is_on()?;
        let mut open = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: number(card),
            ..Default::default()
        };
        // SAFETY: the structure outlives the call; what was opened is closed by `Opened`.
        match unsafe { D3DKMTOpenAdapterFromLuid(&mut open) } {
            STATUS_SUCCESS => Ok(Opened(open.hAdapter)),
            status => Err(lack_of(status)),
        }
    }

    /// `about` is what the question is about, and becomes the answer. Only called with structures of numbers.
    fn ask<T: Copy>(&self, kind: KMTQUERYADAPTERINFOTYPE, about: T) -> Result<T, Lack> {
        let mut about = about;
        let mut ask = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: (&raw mut about).cast(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        // SAFETY: the buffer is as long as said, and all outlive the call.
        match unsafe { D3DKMTQueryAdapterInfo(&mut ask) } {
            STATUS_SUCCESS => Ok(about),
            status => Err(lack_of(status)),
        }
    }
}

/// `D3DKMT_ADAPTERTYPE`
fn bits(opened: &Opened) -> Result<u32, Lack> {
    opened.ask(KMTQAITYPE_ADAPTERTYPE, 0_u32)
}

/// Whether the card only stands for the processor doing its work. Nothing is said of one that sleeps: no such does.
pub fn is_software(card: &Card) -> Result<bool, Lack> {
    // `SoftwareDevice`
    Ok(bits(&Opened::new(card)?)? & 1 << 2 != 0)
}

pub fn about(card: &Card) -> Result<About, Lack> {
    let (count, _) = parts(card)?;
    let opened = Opened::new(card)?;
    let engine = |n| {
        let of = D3DKMT_NODEMETADATA {
            NodeOrdinalAndAdapterIndex: n,
            ..Default::default()
        };
        // A driver that does not say what it is for has an engine all the same.
        let kind = opened.ask(KMTQAITYPE_NODEMETADATA, of);
        kind.map_or(Engine::Other, |of| engine(of.NodeData.EngineType))
    };
    let sizes = opened.ask(KMTQAITYPE_GETSEGMENTSIZE, D3DKMT_SEGMENTSIZEINFO::default());
    let sizes = sizes.unwrap_or_default();
    let is_said = |size: u64| (1..1 << 48).contains(&size).then_some(size);
    Ok(About {
        kind: kind(bits(&opened)?),
        engines: (0..count).map(engine).collect(),
        dedicated: is_said(sizes.DedicatedVideoMemorySize),
        shared: is_said(sizes.SharedSystemMemorySize),
    })
}

fn engine(kind: DXGK_ENGINE_TYPE) -> Engine {
    match kind {
        DXGK_ENGINE_TYPE_3D => Engine::Draw,
        DXGK_ENGINE_TYPE_COPY => Engine::Copy,
        DXGK_ENGINE_TYPE_VIDEO_ENCODE => Engine::Encode,
        DXGK_ENGINE_TYPE_VIDEO_DECODE => Engine::Decode,
        _ => Engine::Other,
    }
}

fn kind(bits: u32) -> Kind {
    // `HybridDiscrete` and `HybridIntegrated`, which Windows sets where there is one of each.
    match (bits & 1 << 4 != 0, bits & 1 << 5 != 0) {
        (true, false) => Kind::Separate,
        (false, true) => Kind::BuiltIn,
        _ => Kind::Unsaid,
    }
}

/// This has the driver look at the card, which keeps it awake: only ask while others use it (SM-REQ-331).
pub fn sensors(card: &Card, about: &About) -> Result<Sensors, Lack> {
    let opened = Opened::new(card)?;
    let of = opened.ask(
        KMTQAITYPE_ADAPTERPERFDATA,
        D3DKMT_ADAPTER_PERFDATA::default(),
    )?;
    let caps = D3DKMT_ADAPTER_PERFDATACAPS::default();
    let caps = opened.ask(KMTQAITYPE_ADAPTERPERFDATA_CAPS, caps);
    // How fast another engine runs says nothing of the one that draws.
    let node = drawing(&about.engines).and_then(|n| {
        let of = D3DKMT_NODE_PERFDATA {
            NodeOrdinal: n,
            ..Default::default()
        };
        opened.ask(KMTQAITYPE_NODEPERFDATA, of).ok()
    });
    let (caps, node) = (caps.unwrap_or_default(), node.unwrap_or_default());
    Ok(said(&of, &caps, &node))
}

fn drawing(engines: &[Engine]) -> Option<u32> {
    let place = engines.iter().position(|e| *e == Engine::Draw);
    place.map(|n| n as u32)
}

fn said(
    of: &D3DKMT_ADAPTER_PERFDATA,
    caps: &D3DKMT_ADAPTER_PERFDATACAPS,
    node: &D3DKMT_NODE_PERFDATA,
) -> Sensors {
    // Tenths of a degree. No card that is at work is hotter than that.
    let degrees = |n: u32| (1..=1500).contains(&n).then(|| f64::from(n) / 10.);
    let hertz = |n: u64| (1..=20_000_000_000).contains(&n).then_some(n);
    Sensors {
        fan: (1..=100_000).contains(&of.FanRPM).then_some(of.FanRPM),
        memory_clock: hertz(of.MemoryFrequency),
        temperature: degrees(of.Temperature),
        hottest: degrees(caps.TemperatureMax),
        clock: hertz(node.Frequency),
        fastest: hertz(node.MaxFrequency.max(node.MaxFrequencyOC)),
        // Tenths of a percent, and for a moment it may be more than the most.
        power: (1..=2000)
            .contains(&of.Power)
            .then(|| f64::from(of.Power) / 1000.),
    }
}

/// How many engines and how many parts of memory it has.
fn parts(card: &Card) -> Result<(u32, u32), Lack> {
    plug::power(card).is_on()?;
    let all = ask(card, D3DKMT_QUERYSTATISTICS_ADAPTER, None, 0).map_err(lack_of)?;
    // SAFETY: the answer is of the kind asked for, and all of it numbers.
    let all = unsafe { all.AdapterInformation };
    match (all.NodeCount, all.NbSegments) {
        (1..=MOST, 0..=MOST) => Ok((all.NodeCount, all.NbSegments)),
        _ => Err(Lack::Unreasonable),
    }
}

pub fn whole(card: &Card) -> Result<Whole, Lack> {
    let (engines, segments) = parts(card)?;
    let engine = |n| {
        let (of, taken) = taken(|| ask(card, D3DKMT_QUERYSTATISTICS_NODE, None, n));
        // SAFETY: as above.
        let of = unsafe { of.map_err(lack_of)?.NodeInformation };
        Ok((of.GlobalInformation.RunningTime as u64, taken))
    };
    let engines = (0..engines).map(engine).collect::<Result<_, Lack>>()?;
    let (mut dedicated, mut shared) = (0_u64, 0_u64);
    let mut borrowed = Vec::with_capacity(segments as usize);
    for n in 0..segments {
        let of = ask(card, D3DKMT_QUERYSTATISTICS_SEGMENT, None, n).map_err(lack_of)?;
        // SAFETY: as above.
        let of = unsafe { of.SegmentInformation };
        let to = if of.Aperture != 0 {
            &mut shared
        } else {
            &mut dedicated
        };
        *to = to.saturating_add(of.BytesResident);
        borrowed.push(of.Aperture != 0);
    }
    Ok(Whole {
        engines,
        dedicated,
        shared,
        borrowed,
    })
}

/// What one process has of it. None for one that has nothing to do with this card.
///
/// Its memory is what it takes at the moment, which Windows' own counters call the local usage. What they call the
/// dedicated usage counts what several share once for each of them: of all processes it comes to more than twice what
/// is in use on the whole card.
pub fn of_process(card: &Card, borrowed: &[bool], process: &Process) -> Result<Option<Own>, Lack> {
    let all = match ask(
        card,
        D3DKMT_QUERYSTATISTICS_PROCESS_ADAPTER,
        Some(process),
        0,
    ) {
        Ok(all) => all,
        Err(STATUS_INVALID_PARAMETER) => return Ok(None),
        Err(status) => return Err(lack_of(status)),
    };
    // SAFETY: the answer is of the kind asked for, and all of it numbers.
    let all = unsafe { all.ProcessAdapterInformation };
    if all.NodeCount > MOST {
        return Err(Lack::Unreasonable);
    }
    let engine = |n| {
        let of = ask(card, D3DKMT_QUERYSTATISTICS_PROCESS_NODE, Some(process), n);
        // SAFETY: as above.
        let of = unsafe { of.map_err(lack_of)?.ProcessNodeInformation };
        Ok(of.RunningTime as u64)
    };
    let (engines, taken) = taken(|| (0..all.NodeCount).map(engine).collect::<Result<_, Lack>>());
    Ok(Some(Own {
        engines: engines?,
        taken,
        memory: memory_of(card, borrowed, process, all.NbSegments),
    }))
}

fn memory_of(
    card: &Card,
    borrowed: &[bool],
    process: &Process,
    segments: u32,
) -> Result<(u64, u64), Lack> {
    if segments as usize > borrowed.len() {
        return Err(Lack::Unreasonable);
    }
    let (mut dedicated, mut shared) = (0_u64, 0_u64);
    for (n, is_borrowed) in (0..segments).zip(borrowed) {
        let kind = D3DKMT_QUERYSTATISTICS_PROCESS_SEGMENT;
        let of = ask(card, kind, Some(process), n).map_err(lack_of)?;
        // SAFETY: as above.
        let of = unsafe { of.ProcessSegmentInformation };
        let to = if *is_borrowed {
            &mut shared
        } else {
            &mut dedicated
        };
        *to = to.saturating_add(of.BytesCommitted);
    }
    Ok((dedicated, shared))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_card_does_not_measure_is_not_0() {
        let (mut of, mut caps, mut node) = Default::default();
        assert_eq!(said(&of, &caps, &node), Sensors::default());
        (of.Temperature, of.Power, caps.TemperatureMax) = (367, 21, 880);
        (node.Frequency, node.MaxFrequency) = (322_000_000, 3_090_000_000);
        let is = Sensors {
            fan: None,
            memory_clock: None,
            temperature: Some(36.7),
            hottest: Some(88.),
            clock: Some(322_000_000),
            fastest: Some(3_090_000_000),
            power: Some(0.021),
        };
        assert_eq!(said(&of, &caps, &node), is);
        (of.Temperature, of.Power, node.Frequency) = (u32::MAX, u32::MAX, u64::MAX);
        let odd = said(&of, &caps, &node);
        assert_eq!((odd.temperature, odd.power, odd.clock), (None, None, None));
    }

    #[test]
    fn only_the_engine_that_draws_says_how_fast_that_runs() {
        assert_eq!(drawing(&[Engine::Copy, Engine::Draw]), Some(1));
        assert_eq!(drawing(&[Engine::Decode, Engine::Copy]), None);
    }

    #[test]
    fn which_card_is_in_the_processor_is_what_windows_says() {
        // As a desktop computer with both has them.
        assert_eq!(kind(0b10_0011_0010_0011), Kind::BuiltIn);
        assert_eq!(kind(0b11_0001_1011), Kind::Separate);
        assert_eq!(kind(0b1011), Kind::Unsaid);
    }
}
