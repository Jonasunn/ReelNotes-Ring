//! Added for ReelNotes plugins (docs/PLUGINS.md, "One parking lot"): once `set_host` has been
//! called, every park and unpark goes to ReelNotes' table of waiting threads.

use crate::parking_lot as own;
use crate::{FilterOp, ParkResult, ParkToken, RequeueOp, UnparkResult, UnparkToken};
use core::sync::atomic::{AtomicPtr, Ordering};
use std::time::Instant;

/// The same layout as `HostParkingLot` in reelnotes-plugin-api.
#[repr(C)]
#[allow(clippy::type_complexity, missing_docs)]
pub struct HostParkingLot {
    pub park: unsafe fn(usize, &mut dyn FnMut() -> bool, &mut dyn FnMut(), &mut dyn FnMut(usize, bool), usize, Option<Instant>) -> (u8, usize),
    pub unpark_one: unsafe fn(usize, &mut dyn FnMut([usize; 4]) -> usize) -> [usize; 4],
    pub unpark_all: unsafe fn(usize, usize) -> usize,
    pub unpark_requeue: unsafe fn(usize, usize, &mut dyn FnMut() -> u8, &mut dyn FnMut(u8, [usize; 4]) -> usize) -> [usize; 4],
    pub unpark_filter: unsafe fn(usize, &mut dyn FnMut(usize) -> u8, &mut dyn FnMut([usize; 4]) -> usize) -> [usize; 4],
}

static HOST: AtomicPtr<HostParkingLot> = AtomicPtr::new(core::ptr::null_mut());

/// Sends all parking to ReelNotes from now on.
///
/// # Safety
/// `host` must be what `Host::parking_lot()` returned (it lives as long as the program), and
/// no thread may be parked in this copy's own table.
pub unsafe fn set_host(host: *const HostParkingLot) {
    HOST.store(host as *mut _, Ordering::Release);
}

#[inline]
fn host() -> Option<&'static HostParkingLot> {
    // SAFETY: null, or the static that set_host was given
    unsafe { HOST.load(Ordering::Acquire).as_ref() }
}

fn result(r: [usize; 4]) -> UnparkResult {
    let mut u = UnparkResult::default();
    u.unparked_threads = r[0];
    u.requeued_threads = r[1];
    u.have_more_threads = r[2] != 0;
    u.be_fair = r[3] != 0;
    u
}

fn op_from(n: u8) -> RequeueOp {
    match n {
        1 => RequeueOp::UnparkOneRequeueRest,
        2 => RequeueOp::RequeueAll,
        3 => RequeueOp::UnparkOne,
        4 => RequeueOp::RequeueOne,
        _ => RequeueOp::Abort,
    }
}

fn op_number(op: RequeueOp) -> u8 {
    match op {
        RequeueOp::Abort => 0,
        RequeueOp::UnparkOneRequeueRest => 1,
        RequeueOp::RequeueAll => 2,
        RequeueOp::UnparkOne => 3,
        RequeueOp::RequeueOne => 4,
    }
}

/// See `parking_lot::park`.
///
/// # Safety
/// As `parking_lot::park`.
pub unsafe fn park(
    key: usize,
    validate: impl FnOnce() -> bool,
    before_sleep: impl FnOnce(),
    timed_out: impl FnOnce(usize, bool),
    park_token: ParkToken,
    timeout: Option<Instant>,
) -> ParkResult {
    let Some(h) = host() else { return own::park(key, validate, before_sleep, timed_out, park_token, timeout) };
    // each is called at most once
    let (mut v, mut b, mut t) = (Some(validate), Some(before_sleep), Some(timed_out));
    let r = (h.park)(
        key,
        &mut || v.take().map_or(false, |f| f()),
        &mut || {
            if let Some(f) = b.take() {
                f()
            }
        },
        &mut |k, last| {
            if let Some(f) = t.take() {
                f(k, last)
            }
        },
        park_token.0,
        timeout,
    );
    match r {
        (0, token) => ParkResult::Unparked(UnparkToken(token)),
        (1, _) => ParkResult::Invalid,
        _ => ParkResult::TimedOut,
    }
}

/// See `parking_lot::unpark_one`.
///
/// # Safety
/// As `parking_lot::unpark_one`.
pub unsafe fn unpark_one(key: usize, callback: impl FnOnce(UnparkResult) -> UnparkToken) -> UnparkResult {
    let Some(h) = host() else { return own::unpark_one(key, callback) };
    let mut c = Some(callback);
    result((h.unpark_one)(key, &mut |r| c.take().map_or(0, |f| f(result(r)).0)))
}

/// See `parking_lot::unpark_all`.
///
/// # Safety
/// As `parking_lot::unpark_all`.
pub unsafe fn unpark_all(key: usize, unpark_token: UnparkToken) -> usize {
    match host() {
        Some(h) => (h.unpark_all)(key, unpark_token.0),
        None => own::unpark_all(key, unpark_token),
    }
}

/// See `parking_lot::unpark_requeue`.
///
/// # Safety
/// As `parking_lot::unpark_requeue`.
pub unsafe fn unpark_requeue(
    key_from: usize,
    key_to: usize,
    validate: impl FnOnce() -> RequeueOp,
    callback: impl FnOnce(RequeueOp, UnparkResult) -> UnparkToken,
) -> UnparkResult {
    let Some(h) = host() else { return own::unpark_requeue(key_from, key_to, validate, callback) };
    let (mut v, mut c) = (Some(validate), Some(callback));
    result((h.unpark_requeue)(
        key_from,
        key_to,
        &mut || v.take().map_or(0, |f| op_number(f())),
        &mut |op, r| c.take().map_or(0, |f| f(op_from(op), result(r)).0),
    ))
}

/// See `parking_lot::unpark_filter`.
///
/// # Safety
/// As `parking_lot::unpark_filter`.
pub unsafe fn unpark_filter(
    key: usize,
    mut filter: impl FnMut(ParkToken) -> FilterOp,
    callback: impl FnOnce(UnparkResult) -> UnparkToken,
) -> UnparkResult {
    let Some(h) = host() else { return own::unpark_filter(key, filter, callback) };
    let mut c = Some(callback);
    result((h.unpark_filter)(
        key,
        &mut |t| match filter(ParkToken(t)) {
            FilterOp::Unpark => 0,
            FilterOp::Skip => 1,
            FilterOp::Stop => 2,
        },
        &mut |r| c.take().map_or(0, |f| f(result(r)).0),
    ))
}
