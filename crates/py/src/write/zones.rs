//! How far a time is away from UTC.

use peek::Slot;
use pyo3::exceptions::PyOverflowError;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDateTime, PyDelta, PyDeltaAccess, PyTzInfo, PyTzInfoAccess};

use crate::write::classes::{Class, Kind};
use crate::write::known::Known;

/// So many zones are remembered.
const MOST: usize = 8;

/// What is known about the zones of `datetime.timezone`. They always stay where they are.
#[derive(Default)]
pub(super) struct Zones {
    /// Some of the last ones, each of them at its `spot`, and how many seconds they are ahead.
    last: [Option<(Py<PyTzInfo>, i32)>; MOST],
    /// Where such a zone has this itself, once somebody has asked for it.
    slot: Option<Option<Slot>>,
    /// The function `utcoffset` of `zoneinfo.ZoneInfo`. If it is called this way, Python does not
    /// have to make an object for each call that only knows the function and the zone.
    pub of_zone_info: Option<Py<PyAny>>,
}

/// Where a zone with this address is remembered.
#[inline(always)]
fn spot(address: usize) -> usize {
    // Two objects never have less than 16 bytes between them.
    address / 16 % MOST
}

impl Known {
    /// The same as `offset`, but there is no answer if finding out would take some time.
    #[inline(always)]
    pub fn known_offset(&self, time: &Bound<'_, PyDateTime>) -> Option<Option<i32>> {
        let address = match &self.direct {
            Some(direct) => direct.zone_address(time),
            None => time.get_tzinfo().map_or(0, |zone| zone.as_ptr() as usize),
        };
        if address == 0 {
            return Some(None);
        }
        match &self.zones.last[spot(address)] {
            Some((zone, offset)) if zone.as_ptr() as usize == address => Some(Some(*offset)),
            _ => None,
        }
    }

    /// How many seconds a time is ahead of UTC, if it knows that.
    #[inline(never)]
    pub fn offset(&mut self, time: &Bound<'_, PyDateTime>) -> PyResult<Option<i32>> {
        let py = time.py();
        let Some(zone) = time.get_tzinfo() else { return Ok(None) };
        if let Some(Class { kind: Some(Kind::Zone), .. }) = self.known_class(&zone)
            && let Some(offset) = &self.zones.of_zone_info
        {
            return seconds(&offset.bind(py).call1((zone, time))?);
        }
        if zone.get_type_ptr() != PyTzInfo::utc(py)?.get_type_ptr() {
            return self.offset_at(&zone, time);
        }
        let slot = match &self.zones.slot {
            Some(slot) => slot,
            None => {
                let find = |direct| Slot::of_zones(&direct, py).ok()?;
                self.zones.slot.insert(self.direct.and_then(find))
            }
        };
        let offset = match slot.as_ref().and_then(|slot| slot.get(&zone)) {
            Some(offset) => seconds(&offset)?,
            None => seconds(&zone.call_method1(intern!(py, "utcoffset"), (py.None(),))?)?,
        };
        let spot = spot(zone.as_ptr() as usize);
        self.zones.last[spot] = offset.map(|offset| (zone.unbind(), offset));
        Ok(offset)
    }

    /// The offset of any other zone at some time.
    fn offset_at(
        &mut self,
        zone: &Bound<'_, PyTzInfo>,
        time: &Bound<'_, PyDateTime>,
    ) -> PyResult<Option<i32>> {
        let py = zone.py();
        let utcoffset = intern!(py, "utcoffset");
        if let Some(Kind::Zone) = self.class_of(zone)?.kind {
            return seconds(&zone.call_method1(utcoffset, (time,))?);
        }
        // A zone of pytz that was given to a time directly is still the one of the town hall clock
        // of some hundred years ago. This finds the right one.
        let offset = match zone.getattr_opt(intern!(py, "normalize"))? {
            None => time.call_method0(utcoffset)?,
            Some(normalize) => match normalize.call1((time,)) {
                Ok(time) => time.call_method0(utcoffset)?,
                // Next to the first and the last moment there are no other times to go to.
                Err(e) if e.is_instance_of::<PyOverflowError>(py) => {
                    time.call_method0(utcoffset)?
                }
                Err(e) => return Err(e),
            },
        };
        seconds(&offset)
    }
}

/// How many seconds a `timedelta` has. There can also be `None`.
fn seconds(offset: &Bound<'_, PyAny>) -> PyResult<Option<i32>> {
    if offset.is_none() {
        return Ok(None);
    }
    let offset = offset.cast::<PyDelta>()?;
    Ok(Some(offset.get_days() * 24 * 60 * 60 + offset.get_seconds()))
}
