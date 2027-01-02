//! What is recorded, and how it is kept: counts and lengths of time, never what was typed or in which order
//! (AS-REQ-201, AS-REQ-202). `docs/activity-stats-data.md` has every file and every field of them.
//!
//! [`day`] is what there is of a day, [`code`] how that is written, [`set`] the files that are one whole content at any time,
//! [`copy`] whole contents in one file each, [`place`] how another content takes the place of the one there is, and [`when`]
//! the day and the hour something belongs to.

pub mod code;
pub mod copy;
pub mod day;
pub mod place;
pub mod set;
pub mod sum;
pub mod when;
