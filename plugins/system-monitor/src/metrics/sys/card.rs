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
}

/// Whether the card only stands for the processor doing its work. Nothing is said of one that sleeps: no such does.
pub fn is_software(card: &Card) -> Result<bool, Lack> {
    plug::power(card).is_on()?;
    let mut open = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: number(card),
        ..Default::default()
    };
    let mut kind = 0_u32;
    // SAFETY: all outlive the calls; what was opened is closed once.
    let status = unsafe {
        let opened = D3DKMTOpenAdapterFromLuid(&mut open);
        if opened != STATUS_SUCCESS {
            return Err(lack_of(opened));
        }
        let mut ask = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_ADAPTERTYPE,
            pPrivateDriverData: (&raw mut kind).cast(),
            PrivateDriverDataSize: size_of::<u32>() as u32,
        };
        let status = D3DKMTQueryAdapterInfo(&mut ask);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: open.hAdapter,
        });
        status
    };
    // `D3DKMT_ADAPTERTYPE`: the third bit is `SoftwareDevice`.
    match status {
        STATUS_SUCCESS => Ok(kind & 1 << 2 != 0),
        status => Err(lack_of(status)),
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
    }
    Ok(Whole {
        engines,
        dedicated,
        shared,
    })
}

/// The engines as one process has used them. None for one that has nothing to do with this card.
pub fn of_process(card: &Card, process: &Process) -> Result<Option<Engines>, Lack> {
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
    let count = unsafe { all.ProcessAdapterInformation.NodeCount };
    if count > MOST {
        return Err(Lack::Unreasonable);
    }
    let engine = |n| {
        let kind = D3DKMT_QUERYSTATISTICS_PROCESS_NODE;
        let (of, taken) = taken(|| ask(card, kind, Some(process), n));
        // SAFETY: as above.
        let of = unsafe { of.map_err(lack_of)?.ProcessNodeInformation };
        Ok((of.RunningTime as u64, taken))
    };
    (0..count)
        .map(engine)
        .collect::<Result<_, Lack>>()
        .map(Some)
}
