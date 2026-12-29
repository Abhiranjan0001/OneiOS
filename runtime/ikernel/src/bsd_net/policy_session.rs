// SPDX-License-Identifier: GPL-3.0-or-later

//! NECP policy-session descriptors. Keep policy data separate from client
//! registrations and share it across descriptor aliases and fork, as XNU does.
//! Policies whose effects cannot be enforced must never be reported as applied.

use super::*;
use crate::bsd_sysctl::{copy_in, copy_out};
use core::sync::atomic::AtomicPtr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const MAX_POLICY: usize = 1024 + 512 + 4096;
const MAX_RECORDS: usize = 1024;
const ORDER: u8 = 2;
const CONDITION: u8 = 3;
const RESULT: u8 = 4;
const ID: u8 = 5;
const ROUTE_RULE: u8 = 10;
const PASS: u8 = 1;

#[repr(C)]
struct Record {
    id: u32,
    len: u32,
    deleting: u8,
    result: u8,
    supported: u8,
    bytes: [u8; MAX_POLICY],
}

#[repr(C)]
struct State {
    lock: shm::Lock,
    next_id: u32,
    priority: u32,
    locked_pid: c_int,
    reported: u8,
    published: u32,
    serial: u64,
    records: [Record; MAX_RECORDS],
}

const MAX_SESSIONS: usize = 64;

#[repr(C)]
struct Published {
    serial: u64,
    session: u64,
    priority: u32,
    count: usize,
    records: [Record; MAX_RECORDS],
}

// One reference per guest process with a local descriptor or fileport.
// Guest PIDs are allocated monotonically. A host PID can be reused.
#[repr(C)]
struct Holder {
    pid: i32,
    session: u64,
    next: *mut Holder,
}

#[repr(C)]
struct Registry {
    lock: shm::Lock,
    serial: u64,
    next_session: u64,
    holders: *mut Holder,
    sessions: [*mut Published; MAX_SESSIONS],
    count: core::sync::atomic::AtomicUsize,
    generation: core::sync::atomic::AtomicU64,
}

static REGISTRY: AtomicPtr<Registry> = AtomicPtr::new(ptr::null_mut());
static PROVIDER_UPLINK_LOGGED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static PROVIDER_NO_UPLINK_LOGGED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Called once before the first guest fork. The arena is shared by all guests.
pub(crate) fn init() {
    super::socket_attrs::init();
    let p = crate::proc::shared_slot(c"necp-policies", size_of::<Registry>()).cast::<Registry>();
    assert!(!p.is_null());
    REGISTRY.store(p, Ordering::Release);
}

pub(crate) fn generation() -> u64 {
    let registry = REGISTRY.load(Ordering::Acquire);
    if registry.is_null() {
        0
    } else {
        unsafe { (*registry).generation.load(Ordering::Acquire) }
    }
}

pub(super) struct Mapping(*mut State, u64);

fn retain(pid: i32, session: Option<u64>) -> Option<u64> {
    let registry = REGISTRY.load(Ordering::Acquire);
    if registry.is_null() {
        return None;
    }
    // SAFETY: only the shared registry lock reads or changes the list.
    unsafe {
        let _hold = shm::Hold::new(&(*registry).lock);
        let r = &mut *registry;
        let session = session.unwrap_or_else(|| {
            r.next_session = r.next_session.wrapping_add(1).max(1);
            r.next_session
        });
        let holder = shm::make::<Holder>(1);
        *holder = Holder { pid, session, next: r.holders };
        r.holders = holder;
        Some(session)
    }
}

impl Mapping {
    fn new() -> Result<Self, c_int> {
        // SAFETY: anonymous shared mappings are zero-filled. All zero is a
        // valid empty state, including the shared lock. Touch records lazily.
        let p = unsafe {
            mmap(ptr::null_mut(), size_of::<State>(), PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0)
        };
        if p == MAP_FAILED {
            return Err(d::err(errno()));
        }
        let state = p.cast::<State>();
        unsafe {
            (*state).next_id = 1;
            (*state).priority = 10;
        }
        let Some(session) = retain(crate::proc::self_pid(), None) else {
            unsafe { munmap(p, size_of::<State>()) };
            return Err(d::err(ENODEV));
        };
        Ok(Self(state, session))
    }

    pub(super) fn inherit(&self, child: i32) {
        // Reserve before the host fork so the parent's close cannot race
        // the child's first instruction. A failed spawn also destroys its task.
        let _ = retain(child, Some(self.1));
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        release(crate::proc::self_pid(), Some(self.1));
        // SAFETY: this process owns this mapping until the descriptor is gone.
        unsafe {
            munmap(self.0.cast(), size_of::<State>());
        }
    }
}

// A killed task does not run Mapping::drop. Its reaper holds no local
// mapping, so releases are keyed solely by shared session and guest PID.
pub(crate) fn process_exit(pid: i32) {
    release(pid, None);
}

fn release(pid: i32, session: Option<u64>) {
    let registry = REGISTRY.load(Ordering::Acquire);
    if registry.is_null() {
        return;
    }
    // SAFETY: the registry lock also protects readers of published snapshots.
    unsafe {
        let _hold = shm::Hold::new(&(*registry).lock);
        let r = &mut *registry;
        let mut link = ptr::from_mut(&mut r.holders);
        while !(*link).is_null() {
            let holder = *link;
            let id = (*holder).session;
            if (*holder).pid != pid || session.is_some_and(|wanted| wanted != id) {
                link = ptr::addr_of_mut!((*holder).next);
                continue;
            }
            *link = (*holder).next;
            shm::free(holder.cast());
            let mut other = r.holders;
            while !other.is_null() && (*other).session != id {
                other = (*other).next;
            }
            if other.is_null() {
                if let Some(slot) = r.sessions.iter_mut().find(|p| !p.is_null() && (***p).session == id) {
                    let p = core::mem::replace(slot, ptr::null_mut());
                    r.count.fetch_sub(1, Ordering::Release);
                    r.generation.fetch_add(1, Ordering::Release);
                    shm::free(p.cast());
                }
            }
        }
    }
}

pub(super) fn open() -> Sys {
    // XNU restricts policy sessions to platform binaries with policy privilege.
    // The guest currently models the root credential, not that entitlement.
    // Refuse unprivileged callers rather than expose policy administration.
    if unsafe { (*crate::proc::cred()).euid } != 0 {
        return Sys::fail(d::EACCES_);
    }
    let mapping = match Mapping::new() {
        Ok(m) => m,
        Err(e) => return Sys::fail(e),
    };
    necp_open_with_policy(Some(mapping))
}

// Policy conditions contain a type byte, a flags byte, then the value.
struct Policy<'a> {
    order: u32,
    result: &'a [u8],
    conditions: Vec<&'a [u8]>,
    has_routes: bool,
}

fn parse_policy(mut bytes: &[u8]) -> Option<Policy<'_>> {
    let (mut order, mut result, mut conditions, mut has_routes) = (None, None, Vec::new(), false);
    while !bytes.is_empty() {
        let h = bytes.get(..5)?;
        let len = u32::from_ne_bytes(h[1..5].try_into().ok()?) as usize;
        let (value, rest) = bytes[5..].split_at_checked(len)?;
        match h[0] {
            ORDER if len == 4 && order.is_none() => order = Some(u32::from_ne_bytes(value.try_into().ok()?)),
            RESULT if !value.is_empty() && result.is_none() => result = Some(value),
            CONDITION if len >= 2 => conditions.push(value),
            ROUTE_RULE if len >= 2 => has_routes = true,
            _ => return None,
        }
        bytes = rest;
    }
    if conditions.is_empty() {
        return None;
    }
    Some(Policy { order: order?, result: result?, conditions, has_routes })
}

fn policy_interface(result: &[u8]) -> Option<&[u8]> {
    let name = match result {
        // XNU's IP_TUNNEL result starts with a secondary IP-output action.
        // Support no action and PASS, which applies after routing to the tunnel.
        [6, secondary @ ..] => {
            let (secondary, name) = secondary.split_at_checked(4)?;
            if !matches!(u32::from_ne_bytes(secondary.try_into().ok()?), 0 | 1) {
                return None;
            }
            name
        }
        [12, name @ ..] => name,
        _ => return None,
    };
    let name = before_nul(name);
    (!name.is_empty() && name.len() < IFNAMSIZ).then_some(name)
}

fn supported_policy(policy: &Policy<'_>) -> bool {
    let result_ok = match policy.result {
        [1] | [3] | [16] | [17] => true,
        [1 | 3, rest @ ..] if rest.len() == 4 => true,
        [2, rest @ ..] if rest.len() == 4 => true,
        [6 | 12, ..] => policy_interface(policy.result).is_some(),
        [14 | 15 | 18, rest @ ..] if rest.len() == 16 => true,
        [19, rest @ ..] if rest.len() == 64 => true,
        _ => false,
    };
    !policy.has_routes
        && result_ok
        && policy.conditions.iter().all(|c| {
            c[1] & !3 == 0
                && match c[0] {
                    0 | 8 | 17 | 25 | 26 | 27 | 31 | 32 => c.len() == 2,
                    1 | 2 => c.len() == 18,
                    3 => c.len() > 2 && before_nul(&c[2..]).len() <= 253,
                    4 => c.len() > 2 && !before_nul(&c[2..]).is_empty(),
                    // XNU uses an empty value for the NECP match entitlement
                    // and a NUL-terminated name for a custom entitlement.
                    5 => c[1] == 0 && (c.len() == 2 || valid_entitlement_name(&c[2..])),
                    6 => c.len() == 6 || c.len() == 10,
                    7 | 40 => c.len() == 6,
                    9 | 29 => c.len() > 2,
                    10 => c.len() == 10,
                    11 | 19 => c.len() == 4,
                    12 | 13 | 20 | 21 => c.len() == 31 && endpoint(&c[3..]).is_some(),
                    14 | 15 | 22 | 23 => c.len() == 58 && endpoint(&c[2..]).zip(endpoint(&c[30..])).is_some(),
                    18 => c.len() == 2 || c.len() == 3,
                    24 => c.len() == 2 || c.len() == 6,
                    43 => c.len() == 14,
                    _ => false,
                }
        })
}

fn policy_result(bytes: &[u8]) -> Option<(u8, bool)> {
    let policy = parse_policy(bytes)?;
    Some((policy.result[0], supported_policy(&policy)))
}

fn publish(state: &mut State, session: u64) -> Result<(), c_int> {
    let registry = REGISTRY.load(Ordering::Acquire);
    if registry.is_null() {
        return Err(d::err(ENODEV));
    }
    // Validate the entire update before replacing the live snapshot.
    let mut records: Vec<_> = state.records.iter().filter(|r| r.id != 0 && r.deleting == 0).collect();
    if records.iter().any(|r| r.supported == 0) {
        if state.reported == 0 {
            let mut seen = Vec::new();
            for record in records.iter().filter(|r| r.supported == 0) {
                let policy = parse_policy(&record.bytes[..record.len as usize]).unwrap();
                let kinds: Vec<_> = policy.conditions.iter().map(|c| c[0]).collect();
                let signature = (record.result, kinds);
                if seen.len() < 16 && !seen.contains(&signature) {
                    logf!(
                        "ikernel: NECP session: unsupported result %u, conditions %s",
                        record.result as u32,
                        std::ffi::CString::new(format!("{:?}", signature.1)).unwrap().as_ptr()
                    );
                    seen.push(signature);
                }
            }
            state.reported = 1;
        }
        return Err(d::ENOTSUP_);
    }
    records.sort_unstable_by_key(|r| (parse_policy(&r.bytes[..r.len as usize]).unwrap().order, r.id));
    // SAFETY: registry and published snapshots are in the shared arena. The
    // registry lock serializes publication, readers and removal.
    unsafe {
        let _hold = shm::Hold::new(&(*registry).lock);
        let r = &mut *registry;
        let slot = if state.published != 0 {
            let index = (state.published - 1) as usize;
            if index >= MAX_SESSIONS || r.sessions[index].is_null() || (*r.sessions[index]).serial != state.serial {
                return Err(d::EPERM_);
            }
            index
        } else {
            let index = r.sessions.iter().position(|p| p.is_null()).ok_or(d::ENOSPC_)?;
            r.sessions[index] = shm::alloc(size_of::<Published>()).cast();
            r.serial = r.serial.wrapping_add(1).max(1);
            (*r.sessions[index]).serial = r.serial;
            (*r.sessions[index]).session = session;
            state.published = index as u32 + 1;
            state.serial = r.serial;
            r.count.fetch_add(1, Ordering::Release);
            index
        };
        let snapshot = &mut *r.sessions[slot];
        snapshot.priority = state.priority;
        snapshot.count = records.len();
        for (i, record) in records.iter().enumerate() {
            ptr::copy_nonoverlapping(*record, ptr::addr_of_mut!(snapshot.records[i]), 1);
        }
        r.generation.fetch_add(1, Ordering::Release);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Endpoint {
    pub(super) ip: IpAddr,
    port: u16,
}

fn endpoint(bytes: &[u8]) -> Option<Endpoint> {
    let port = u16::from_be_bytes(bytes.get(2..4)?.try_into().ok()?);
    let ip = match (bytes.first()?, bytes.get(1)?) {
        (16, 2) => IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(bytes.get(4..8)?).ok()?)),
        (28, 30) => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes.get(8..24)?).ok()?)),
        _ => return None,
    };
    Some(Endpoint { ip, port })
}

fn prefix_matches(a: IpAddr, b: IpAddr, prefix: u8) -> bool {
    match (a, b) {
        (IpAddr::V4(a), IpAddr::V4(b)) if prefix <= 32 => {
            prefix == 0 || (u32::from(a) ^ u32::from(b)) >> (32 - prefix) == 0
        }
        (IpAddr::V6(a), IpAddr::V6(b)) if prefix <= 128 => {
            prefix == 0 || (u128::from(a) ^ u128::from(b)) >> (128 - prefix) == 0
        }
        _ => false,
    }
}

struct Flow {
    pid: i32,
    uid: u32,
    real_uid: u32,
    uuid: [u8; 16],
    path: [u8; 512],
    protocol: Option<u16>,
    socket_flow: bool,
    delegated_platform: Option<bool>,
    bound: Option<[u8; 16]>,
    bound_flags: [u32; 3],
    has_client: bool,
    client_flags: u32,
    local: Option<Endpoint>,
    remote: Option<Endpoint>,
    domain: [u8; 253],
    account: Option<Vec<u8>>,
}

impl Flow {
    fn update_bound_flags(&mut self) {
        self.bound_flags = self.bound.as_ref().map_or([0; 3], |name| bsd_if::policy_interface_flags(before_nul(name)));
    }
}

fn bound_flags_match(value: &[u8], actual: [u32; 3], negative: bool) -> bool {
    let Some(value) = value.get(..12) else { return false };
    let masks = value.chunks_exact(4).map(|word| u32::from_ne_bytes(word.try_into().unwrap()));
    if negative {
        masks.zip(actual).all(|(mask, flags)| mask & flags == 0)
    } else {
        masks.zip(actual).all(|(mask, flags)| mask == 0 || mask & flags != 0)
    }
}

fn domain_matches(host: &[u8], pattern: &[u8], exact: bool) -> bool {
    let host = before_nul(host);
    let host = host.strip_suffix(b".").unwrap_or(host);
    let pattern = before_nul(pattern);
    let pattern = pattern.strip_prefix(b"*.").or_else(|| pattern.strip_prefix(b".")).unwrap_or(pattern);
    let pattern = pattern.strip_suffix(b".").unwrap_or(pattern);
    !host.is_empty()
        && !pattern.is_empty()
        && (host.eq_ignore_ascii_case(pattern)
            || (!exact
                && host.len() > pattern.len()
                && host[host.len() - pattern.len() - 1] == b'.'
                && host[host.len() - pattern.len()..].eq_ignore_ascii_case(pattern)))
}

fn valid_entitlement_name(value: &[u8]) -> bool {
    value.len() > 1 && value.len() <= 256 && value.last() == Some(&0) && !value[..value.len() - 1].contains(&0)
}

fn entitlement_condition(value: &[u8], has: impl Fn(&std::ffi::CStr) -> bool) -> bool {
    if value.is_empty() {
        return has(c"com.apple.private.necp.match") || has(c"com.apple.developer.CaptiveNetworkPlugin");
    }
    std::ffi::CStr::from_bytes_with_nul(value).is_ok_and(has)
}

fn condition_matches(c: &[u8], flow: &Flow) -> bool {
    let Some((&kind, rest)) = c.split_first() else { return false };
    let Some((&flags, value)) = rest.split_first() else { return false };
    // XNU tests each nonzero mask independently. A negated condition rejects
    // any overlapping bit across all three words.
    if kind == 43 {
        return bound_flags_match(value, flow.bound_flags, flags & 1 != 0);
    }
    // Flow-specific predicates require a socket. A client can still supply
    // protocol, addresses and a domain for the non-flow policy conditions.
    if !flow.socket_flow && matches!(kind, 4 | 5 | 19..=23 | 25 | 26 | 31 | 32) {
        return false;
    }
    // Missing client parameters cannot satisfy even a negated predicate.
    if !flow.socket_flow
        && match kind {
            3 => before_nul(&flow.domain).is_empty(),
            9 => flow.bound.is_none(),
            11 => flow.protocol.is_none(),
            12 | 14 => flow.local.is_none(),
            13 | 15 | 18 => flow.remote.is_none(),
            _ => false,
        }
    {
        return false;
    }
    let u32_value = || value.get(..4).and_then(|v| v.try_into().ok()).map(u32::from_ne_bytes);
    let path = || cbuf(&flow.path);
    let matched = match kind {
        0 | 8 => true,
        1 | 2 => value == flow.uuid,
        3 => domain_matches(&flow.domain, value, flags & 2 != 0),
        4 => flow.account.as_deref().is_some_and(|account| account == before_nul(value)),
        5 => entitlement_condition(value, |key| {
            let mut out = [0u8; 256];
            crate::codesign::entitlement(path(), key, &mut out)
        }),
        6 => u32_value() == Some(flow.pid as u32),
        7 => u32_value() == Some(flow.uid),
        40 => u32_value() == Some(flow.real_uid),
        9 => flow.bound.as_ref().is_some_and(|name| before_nul(name) == before_nul(value)),
        10 => {
            let start = u32::from_ne_bytes(value[..4].try_into().unwrap());
            let end = u32::from_ne_bytes(value[4..8].try_into().unwrap());
            start == 0 && end >= start // Default traffic class until a socket sets one.
        }
        11 | 19 => flow.protocol.is_some_and(|p| value == p.to_ne_bytes()),
        12 | 13 | 20 | 21 => {
            let actual = if matches!(kind, 12 | 20) { flow.local } else { flow.remote };
            value.first().and_then(|&prefix| endpoint(&value[1..]).map(|e| (prefix, e))).is_some_and(|(prefix, e)| {
                actual.is_some_and(|a| prefix_matches(a.ip, e.ip, prefix) && (e.port == 0 || a.port == e.port))
            })
        }
        14 | 15 | 22 | 23 => {
            let actual = if matches!(kind, 14 | 22) { flow.local } else { flow.remote };
            let range = endpoint(value).zip(value.get(28..).and_then(endpoint));
            range.is_some_and(|(start, end)| {
                actual.is_some_and(|a| {
                    a.ip >= start.ip
                        && a.ip <= end.ip
                        && (start.port == 0 || a.port >= start.port)
                        && (end.port == 0 || a.port <= end.port)
                })
            })
        }
        17 => flow.has_client,
        18 => flow.remote.is_some_and(|a| match a.ip {
            IpAddr::V4(v) => v.is_private() || v.is_link_local(),
            IpAddr::V6(v) => v.is_unique_local() || v.is_unicast_link_local(),
        }),
        24 => {
            if value.is_empty() {
                flow.client_flags != 0
            } else {
                u32_value().is_some_and(|f| flow.client_flags & f == f)
            }
        }
        25 => flow.local.is_none_or(|a| a.ip.is_unspecified() && a.port == 0),
        26 => flow.remote.is_none_or(|a| a.ip.is_unspecified() && a.port == 0),
        27 => crate::codesign::validation_category(path()) == 1,
        29 => before_nul(&crate::codesign::signing_identifier(path())) == before_nul(value),
        31 => flow.remote.is_some_and(|a| a.ip.is_loopback()) || flow.local.is_some_and(|a| a.ip.is_loopback()),
        32 => flow.delegated_platform.unwrap_or_else(|| crate::codesign::validation_category(path()) == 1),
        _ => return false,
    };
    if flags & 1 != 0 {
        !matched
    } else {
        matched
    }
}

/// The routing result and agents selected by a policy match. An agent's bool
/// indicates that its interface is required for the flow.
#[derive(Default, Debug)]
pub(crate) struct Decision {
    pub denied: bool,
    pub interface: Option<u32>,
    pub routing_result: u32,
    pub agents: Vec<([u8; 16], bool)>,
}

fn process_flow(pid: i32, flags: u32) -> Option<Flow> {
    let mut path = [0; 512];
    let info = crate::proc::info_with_path(pid, &mut path)?;
    Some(Flow {
        pid,
        uid: info.cred.euid,
        real_uid: info.cred.ruid,
        uuid: info.uuid,
        path,
        protocol: None,
        socket_flow: false,
        delegated_platform: None,
        bound: None,
        bound_flags: [0; 3],
        has_client: true,
        client_flags: flags,
        local: None,
        remote: None,
        domain: [0; 253],
        account: None,
    })
}

fn evaluate(flow: &Flow) -> Decision {
    let registry = REGISTRY.load(Ordering::Acquire);
    let mut decision = Decision::default();
    if registry.is_null() || unsafe { (*registry).count.load(Ordering::Acquire) } == 0 {
        return decision;
    }
    // SAFETY: the registry lock protects the snapshots until matching ends.
    unsafe {
        let _hold = shm::Hold::new(&(*registry).lock);
        let r = &*registry;
        let mut sessions: Vec<_> = r.sessions.iter().copied().filter(|p| !p.is_null()).collect();
        sessions.sort_unstable_by_key(|p| ((**p).priority, (**p).serial));
        for session in sessions {
            let session = &*session;
            let mut skip_to = None;
            let mut removed_types: Vec<([u8; 32], [u8; 32])> = Vec::new();
            for record in &session.records[..session.count] {
                let Some(policy) = parse_policy(&record.bytes[..record.len as usize]) else { continue };
                if skip_to.is_some_and(|order| policy.order < order) {
                    continue;
                }
                skip_to = None;
                // XNU ignores the delegate predicate for an undelegated socket
                // when the policy already identifies the effective app or PID.
                let identifies_app = policy.conditions.iter().any(|c| matches!(c[0], 1 | 6));
                if !policy.conditions.iter().all(|c| {
                    (c[0] == 32 && flow.socket_flow && flow.delegated_platform.is_none() && identifies_app)
                        || condition_matches(c, flow)
                }) {
                    continue;
                }
                match policy.result[0] {
                    1 | 16 => return decision,
                    3 => {
                        decision.denied = true;
                        decision.routing_result = 3;
                        return decision;
                    }
                    2 => {
                        let order = u32::from_ne_bytes(policy.result[1..5].try_into().unwrap());
                        if order == 0 {
                            break;
                        }
                        skip_to = Some(order);
                    }
                    6 | 12 => {
                        decision.interface = policy_interface(policy.result).and_then(bsd_if::interface_index);
                        decision.denied = decision.interface.is_none();
                        decision.routing_result = if decision.denied { 3 } else { u32::from(policy.result[0]) };
                        return decision;
                    }
                    14 | 15 => {
                        let uuid = policy.result[1..17].try_into().unwrap();
                        let scoped = policy.result[0] == 15;
                        if netagent::lookup(uuid).is_some_and(|agent| {
                            removed_types.iter().any(|(domain, ty)| *domain == agent.domain && *ty == agent.agent_type)
                        }) {
                            continue;
                        }
                        if !decision.agents.iter().any(|(id, _)| *id == uuid) && decision.agents.len() < 16 {
                            decision.agents.push((uuid, scoped));
                        }
                    }
                    18 => {
                        let uuid: [u8; 16] = policy.result[1..17].try_into().unwrap();
                        decision.agents.retain(|(id, _)| *id != uuid);
                    }
                    19 => {
                        let domain: [u8; 32] = policy.result[1..33].try_into().unwrap();
                        let ty: [u8; 32] = policy.result[33..65].try_into().unwrap();
                        decision.agents.retain(|(id, _)| {
                            !netagent::lookup(*id).is_some_and(|a| a.domain == domain && a.agent_type == ty)
                        });
                        if removed_types.len() < 4 {
                            removed_types.push((domain, ty));
                        }
                    }
                    17 => (),
                    _ => {
                        decision.denied = true;
                        decision.routing_result = 3;
                        return decision;
                    }
                }
            }
        }
    }
    decision
}

fn apply_client_parameters(flow: &mut Flow, mut parameters: &[u8]) {
    // NECP client parameters are packed type/length/value records. The address
    // conditions carry a prefix byte before the sockaddr union. Endpoints carry
    // the sockaddr union directly. Ignore truncated records and unknown types.
    while let Some(header) = parameters.get(..5) {
        let len = u32::from_ne_bytes(header[1..5].try_into().unwrap()) as usize;
        let Some(value) = parameters.get(5..).and_then(|v| v.get(..len)) else { break };
        match header[0] {
            3 if !value.is_empty() => {
                flow.domain.fill(0);
                let name = before_nul(value);
                let len = name.len().min(flow.domain.len());
                flow.domain[..len].copy_from_slice(&name[..len]);
            }
            4 if !before_nul(value).is_empty() => flow.account = Some(before_nul(value).to_vec()),
            9 if !value.is_empty() && value.len() <= 16 => {
                let name = before_nul(value);
                if !name.is_empty() {
                    let mut bound = [0; 16];
                    bound[..name.len()].copy_from_slice(name);
                    flow.bound = Some(bound);
                }
            }
            11 if value.len() >= 2 => {
                flow.protocol = Some(u16::from_ne_bytes(value[..2].try_into().unwrap()) as u8 as u16)
            }
            11 if value.len() == 1 => flow.protocol = Some(u16::from(value[0])),
            12 | 13 if value.len() >= 29 => {
                if let Some(addr) = endpoint(&value[1..]) {
                    if header[0] == 12 {
                        flow.local = Some(addr);
                    } else {
                        flow.remote = Some(addr);
                    }
                }
            }
            200 | 201 if value.len() >= 28 => {
                if let Some(addr) = endpoint(value) {
                    if header[0] == 200 {
                        flow.local = Some(addr);
                    } else {
                        flow.remote = Some(addr);
                    }
                }
            }
            250 if value.len() >= 4 => flow.client_flags = u32::from_ne_bytes(value[..4].try_into().unwrap()),
            _ => (),
        }
        parameters = &parameters[5 + len..];
    }
}

pub(crate) fn evaluate_client(pid: i32, flags: u32, parameters: &[u8]) -> Decision {
    process_flow(pid, flags)
        .map(|mut flow| {
            apply_client_parameters(&mut flow, parameters);
            flow.update_bound_flags();
            evaluate(&flow)
        })
        .unwrap_or_default()
}

pub(super) fn host_endpoint(storage: &sockaddr_storage) -> Option<Endpoint> {
    // SAFETY: the family selects the corresponding initialized sockaddr layout.
    unsafe {
        match c_int::from(storage.ss_family) {
            AF_INET => {
                let sin = &*ptr::from_ref(storage).cast::<sockaddr_in>();
                Some(Endpoint {
                    ip: Ipv4Addr::from(sin.sin_addr.s_addr.to_ne_bytes()).into(),
                    port: u16::from_be(sin.sin_port),
                })
            }
            AF_INET6 => {
                let sin = &*ptr::from_ref(storage).cast::<sockaddr_in6>();
                let ip = Ipv6Addr::from(sin.sin6_addr.s6_addr);
                Some(Endpoint {
                    ip: ip.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(ip)),
                    port: u16::from_be(sin.sin6_port),
                })
            }
            _ => None,
        }
    }
}

fn socket_endpoint(fd: c_int, peer: bool) -> Option<Endpoint> {
    let mut storage: sockaddr_storage = unsafe { zeroed() };
    let mut len = size_of::<sockaddr_storage>() as socklen_t;
    let addr = ptr::from_mut(&mut storage).cast();
    let rc = unsafe {
        if peer {
            getpeername(fd, addr, &mut len)
        } else {
            getsockname(fd, addr, &mut len)
        }
    };
    (rc == 0).then(|| host_endpoint(&storage)).flatten()
}

fn check_socket(fd: c_int, destination: Option<&Address>, connected: bool) -> Result<(), c_int> {
    let registry = REGISTRY.load(Ordering::Acquire);
    let has_policy = !registry.is_null() && unsafe { (*registry).count.load(Ordering::Acquire) } != 0;
    if !has_policy && !utun::has_routes() && !utun::has_scope() {
        return Ok(());
    }
    if !matches!(get_socket_int(fd, SO_DOMAIN), Some(AF_INET | AF_INET6)) {
        return Ok(());
    }
    let remote = destination.and_then(|a| host_endpoint(&a.storage)).or_else(|| socket_endpoint(fd, true));
    if remote.is_none() {
        return Ok(()); // A write to an unconnected socket is handled by the host.
    }
    // The tunnel provider must resolve its peer outside its own tunnel.
    // mDNSResponder performs that lookup on the provider's behalf.
    let remote_ip = remote.unwrap().ip;
    // Local proxy and control connections never traverse a packet tunnel.
    if utun::has_routes() && remote_ip.is_loopback() {
        return Ok(());
    }
    if utun::has_routes()
        && !remote_ip.is_multicast()
        && !remote_ip.is_unspecified()
        && (utun::current_is_provider_tree() || utun::delegated_to_provider(fd))
    {
        let Some(index) = bsd_if::physical_uplink() else {
            if !PROVIDER_NO_UPLINK_LOGGED.swap(true, Ordering::Relaxed) {
                logf!("ikernel: tunnel provider has no physical uplink (pid %d)", crate::proc::self_pid());
            }
            return Err(d::err(ENETUNREACH));
        };
        if bound_ifindex(fd) != Ok(index) {
            if connected {
                return Err(d::err(ENETUNREACH));
            }
            let result = bind_socket_to_darwin_if(fd, index);
            if result.err != 0 {
                return Err(result.err);
            }
            if !PROVIDER_UPLINK_LOGGED.swap(true, Ordering::Relaxed) {
                logf!(
                    "ikernel: tunnel provider bound to physical uplink: pid %d interface %u",
                    crate::proc::self_pid(),
                    index
                );
            }
        }
        return Ok(());
    }
    if !has_policy {
        return utun::route_socket(fd, remote.unwrap().ip, connected).map(|_| ());
    }
    let client = client_for_socket(fd);
    let flags = client.as_ref().map_or(0, |c| c.flags);
    let current = crate::proc::self_pid();
    let delegate = super::socket_attrs::delegated_pid(fd).filter(|pid| *pid != current);
    let mut flow = process_flow(delegate.unwrap_or(current), flags).ok_or(d::EPERM_)?;
    if delegate.is_some() {
        let real = process_flow(current, flags).ok_or(d::EPERM_)?;
        flow.delegated_platform = Some(crate::codesign::validation_category(cbuf(&real.path)) == 1);
    }
    flow.socket_flow = true;
    flow.has_client = client.as_ref().is_some_and(|c| c.id != [0; 16]);
    if let Some(client) = client {
        flow.domain = client.domain;
        flow.account = client.account;
    }
    flow.protocol = get_socket_int(fd, libc::SO_PROTOCOL).map(|p| p as u16);
    flow.local = socket_endpoint(fd, false);
    flow.remote = remote;
    let socket_domain = super::socket_attrs::domain(fd);
    if !before_nul(&socket_domain).is_empty() {
        flow.domain = socket_domain;
    }
    let bound = bound_ifindex(fd).unwrap_or(0);
    let name: Option<&[u8]> = match bound {
        bsd_if::IFINDEX_LO => Some(b"lo0"),
        bsd_if::IFINDEX_WIFI => Some(b"en0"),
        bsd_if::IFINDEX_CELL => Some(b"pdp_ip0"),
        bsd_if::IFINDEX_AWDL => Some(b"awdl0"),
        _ => None,
    };
    flow.bound = utun::interface(bound).map(|i| i.name).or_else(|| {
        name.map(|n| {
            let mut out = [0; 16];
            out[..n.len()].copy_from_slice(n);
            out
        })
    });
    flow.update_bound_flags();
    let decision = evaluate(&flow);
    if decision.denied {
        return Err(d::EACCES_);
    }
    let mut interface = decision.interface;
    for (uuid, scoped) in decision.agents {
        let Some(agent) = netagent::lookup(uuid) else {
            if scoped {
                return Err(d::err(ENETUNREACH));
            }
            continue;
        };
        if scoped || agent.flags & 0x40 != 0 {
            let Some(index) = netagent::interface_for_agent(uuid) else {
                return Err(d::err(ENETUNREACH));
            };
            if interface.is_some_and(|i| i != index) {
                return Err(d::err(ENETUNREACH));
            }
            interface = Some(index);
        }
    }
    if let Some(index) = interface {
        // A physical path selected by Network.framework is a candidate uplink.
        // Honor a more specific guest tunnel route before binding that uplink.
        if index < utun::IFINDEX_BASE && utun::route_socket(fd, remote.unwrap().ip, connected)? {
            return Ok(());
        }
        let actual = if index >= utun::IFINDEX_BASE {
            let i = utun::interface(index).ok_or(d::err(ENETUNREACH))?;
            let mut device = [0u8; IFNAMSIZ];
            let mut len = device.len() as socklen_t;
            let same = unsafe { getsockopt(fd, SOL_SOCKET, SO_BINDTODEVICE, device.as_mut_ptr().cast(), &mut len) }
                == 0
                && device == i.linux_name;
            if connected && !same {
                return Err(d::err(ENETUNREACH));
            }
            return utun::bind_socket(fd, index, remote.unwrap().ip);
        } else {
            bound == index
        };
        if !actual {
            if connected {
                return Err(d::err(ENETUNREACH));
            }
            let result = bind_socket_to_darwin_if(fd, index);
            if result.err != 0 {
                return Err(result.err);
            }
        }
        return Ok(());
    }
    utun::route_socket(fd, remote.unwrap().ip, connected).map(|_| ())
}

pub(super) fn check(fd: c_int, destination: Option<&Address>) -> Result<(), c_int> {
    check_socket(fd, destination, false)
}

pub(crate) fn check_connected(fd: c_int) -> Result<(), c_int> {
    check_socket(fd, None, true)
}

fn input(addr: u64, len: usize, max: usize) -> Result<Vec<u8>, c_int> {
    if len == 0 || len > max || addr == 0 {
        return Err(d::EINVAL_);
    }
    let mut bytes = vec![0; len];
    if !copy_in(bytes.as_mut_ptr().cast(), addr, len) {
        return Err(d::EFAULT_);
    }
    Ok(bytes)
}

fn output(addr: u64, cap: usize, bytes: &[u8]) -> Result<(), c_int> {
    if addr == 0 || cap < bytes.len() {
        return Err(d::EINVAL_);
    }
    if !bytes.is_empty() && !copy_out(addr, bytes.as_ptr().cast(), bytes.len()) {
        return Err(d::EFAULT_);
    }
    Ok(())
}

fn id_input(a: &[u64]) -> Result<u32, c_int> {
    let bytes = input(a[2], a[3] as usize, 4)?;
    Ok(u32::from_ne_bytes(bytes.try_into().map_err(|_| d::EINVAL_)?))
}

fn tlv_id(out: &mut Vec<u8>, id: u32) {
    out.push(ID);
    out.extend_from_slice(&4u32.to_ne_bytes());
    out.extend_from_slice(&id.to_ne_bytes());
}

pub(super) fn action(a: &[u64]) -> Sys {
    let _hold = lock::Hold::new(&G_NECP_LOCK);
    // SAFETY: the descriptor registry is locked, and the mapping remains live
    // while the descriptor is registered. Its shared lock covers fork aliases.
    let (p, session) = unsafe {
        let Some(desc) = necp_descriptor(a[0] as c_int) else {
            return Sys::fail(if fcntl(a[0] as c_int, F_GETFD) < 0 { d::EBADF_ } else { d::err(ENODEV) });
        };
        let Some(mapping) = desc.policy_session.as_ref() else { return Sys::fail(d::err(ENODEV)) };
        (mapping.0, mapping.1)
    };
    let _shared = unsafe { shm::Hold::new(&(*p).lock) };
    let state = unsafe { &mut *p };
    let pid = crate::proc::self_pid();
    if state.locked_pid != 0 && state.locked_pid != pid {
        return Sys::fail(d::EPERM_);
    }
    let result: Result<(), c_int> = (|| {
        match a[1] {
            1 => {
                let bytes = input(a[2], a[3] as usize, MAX_POLICY)?;
                let (kind, supported) = policy_result(&bytes).ok_or(d::EINVAL_)?;
                let slot = state.records.iter_mut().find(|r| r.id == 0).ok_or(d::ENOSPC_)?;
                let id = state.next_id;
                if id == 0 {
                    return Err(d::ENOSPC_);
                }
                output(a[4], a[5] as usize, &id.to_ne_bytes())?;
                slot.bytes[..bytes.len()].copy_from_slice(&bytes);
                slot.len = bytes.len() as u32;
                slot.result = kind;
                slot.supported = u8::from(supported);
                slot.deleting = 0;
                slot.id = id;
                state.next_id = id.wrapping_add(1);
                state.reported = 0;
            }
            2 | 3 => {
                let id = id_input(a)?;
                let slot =
                    state.records.iter_mut().find(|r| r.id == id && id != 0 && r.deleting == 0).ok_or(d::ENOENT_)?;
                if a[1] == 2 {
                    output(a[4], a[5] as usize, &slot.bytes[..slot.len as usize])?;
                } else {
                    slot.deleting = 1;
                }
            }
            4 => {
                publish(state, session)?;
                for record in &mut state.records {
                    if record.deleting != 0 {
                        record.id = 0;
                        record.deleting = 0;
                    }
                }
            }
            5 => {
                let mut bytes = Vec::new();
                for record in &state.records {
                    if record.id != 0 && record.deleting == 0 {
                        tlv_id(&mut bytes, record.id);
                    }
                }
                output(a[4], a[5] as usize, &bytes)?;
            }
            6 => {
                for record in &mut state.records {
                    if record.id != 0 {
                        record.deleting = 1;
                    }
                }
            }
            7 => {
                let priority = u32::from_ne_bytes(input(a[2], a[3] as usize, 4)?.try_into().map_err(|_| d::EINVAL_)?);
                if !(1..=11).contains(&priority) {
                    return Err(d::EINVAL_);
                }
                state.priority = priority;
            }
            8 => state.locked_pid = pid,
            9 | 10 => (), // XNU's session service registration actions are no-ops.
            _ => return Err(d::EINVAL_),
        }
        Ok(())
    })();
    match result {
        Ok(()) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(result: &[u8]) -> Vec<u8> {
        let mut b = vec![ORDER, 4, 0, 0, 0, 1, 0, 0, 0, RESULT];
        b.extend_from_slice(&(result.len() as u32).to_ne_bytes());
        b.extend_from_slice(result);
        b.extend_from_slice(&[CONDITION, 2, 0, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn published_policy_lives_until_last_alias_or_task_exit() {
        if !super::super::tests::isolated_necp_monitor() {
            return;
        }
        init();
        let mapping = Mapping::new().unwrap();
        let first = mapping.1;
        // SAFETY: the isolated process exclusively owns this staged policy.
        unsafe { publish(&mut *mapping.0, first).unwrap() };
        let published = generation();
        mapping.inherit(2);
        drop(mapping);
        assert_eq!(generation(), published);
        process_exit(2);
        assert_eq!(generation(), published + 1);
        process_exit(2);
        assert_eq!(generation(), published + 1);

        let mapping = Mapping::new().unwrap();
        assert_ne!(first, mapping.1);
        unsafe { publish(&mut *mapping.0, mapping.1).unwrap() };
        let published = generation();
        process_exit(crate::proc::self_pid());
        assert_eq!(generation(), published + 1);
        drop(mapping);
        assert_eq!(generation(), published + 1);
    }

    #[test]
    fn validates_tlvs_and_distinguishes_unenforceable_results() {
        assert_eq!(policy_result(&policy(&[PASS])), Some((PASS, true)));
        assert_eq!(policy_result(&policy(&[5, 1, 2, 3, 4])), Some((5, false)));
        assert_eq!(policy_result(&policy(&[PASS, 1])), Some((PASS, false)));
        assert_eq!(policy_result(&policy(&[])), None);
        let mut truncated = policy(&[PASS]);
        truncated.pop();
        assert_eq!(policy_result(&truncated), None);
        assert_eq!(policy_result(&[RESULT, 1, 0, 0, 0, PASS]), None);
    }

    #[test]
    fn ip_tunnel_policy_reads_the_interface_after_the_secondary_result() {
        let packed = b"\x06\x01\x00\x00\x00utun4\0";
        assert_eq!(policy_result(&policy(packed)), Some((6, true)));
        assert_eq!(policy_interface(packed), Some(b"utun4".as_slice()));
        assert_eq!(policy_interface(b"\x0cutun4\0"), Some(b"utun4".as_slice()));
        assert_eq!(policy_result(&policy(b"\x06utun4\0")), Some((6, false)));
        assert_eq!(policy_result(&policy(b"\x06\x03\x00\x00\x00utun4\0")), Some((6, false)));
    }

    #[test]
    fn bound_interface_flag_conditions_follow_xnu_masks() {
        let mut masks = [0u8; 12];
        for (word, mask) in masks.chunks_exact_mut(4).zip([0x41u32, 0x10, 0x10000]) {
            word.copy_from_slice(&mask.to_ne_bytes());
        }
        let mut record = policy(&[PASS]);
        record.extend_from_slice(&[CONDITION, 14, 0, 0, 0, 43, 0]);
        record.extend_from_slice(&masks);
        assert_eq!(policy_result(&record), Some((PASS, true)));
        assert!(bound_flags_match(&masks, [1, 0x10, 0x10000], false));
        assert!(!bound_flags_match(&masks, [1, 0, 0x10000], false));
        assert!(!bound_flags_match(&masks, [1, 0, 0], true));
        assert!(bound_flags_match(&masks, [0; 3], true));
        assert!(!bound_flags_match(&masks[..8], [0; 3], true));
        record.pop();
        assert_eq!(policy_result(&record), None);
    }

    #[test]
    fn entitlement_policies_are_published_only_with_supported_conditions() {
        let mut generic = policy(&[PASS]);
        generic.extend_from_slice(&[CONDITION, 2, 0, 0, 0, 5, 0]);
        assert_eq!(policy_result(&generic), Some((PASS, true)));
        assert!(entitlement_condition(b"", |key| key == c"com.apple.private.necp.match"));
        assert!(!entitlement_condition(b"", |_| false));

        let mut custom = policy(&[PASS]);
        custom.extend_from_slice(&[CONDITION, 6, 0, 0, 0, 5, 0, b'k', b'e', b'y', 0]);
        assert_eq!(policy_result(&custom), Some((PASS, true)));
        assert!(entitlement_condition(b"key\0", |key| key == c"key"));
        assert!(!entitlement_condition(b"key\0", |_| false));
        custom.pop();
        assert_eq!(policy_result(&custom), None);
        assert!(!valid_entitlement_name(b"key"));
        assert!(!valid_entitlement_name(b"k\0ey\0"));
    }

    #[test]
    fn matches_address_prefixes_and_negative_conditions() {
        let mut flow = Flow {
            pid: 12,
            uid: 501,
            real_uid: 501,
            uuid: [7; 16],
            path: [0; 512],
            protocol: Some(6),
            socket_flow: true,
            delegated_platform: None,
            bound: None,
            bound_flags: [0; 3],
            has_client: true,
            client_flags: 3,
            local: None,
            remote: Some(Endpoint { ip: Ipv4Addr::new(192, 0, 2, 8).into(), port: 443 }),
            domain: [0; 253],
            account: None,
        };
        assert!(condition_matches(&[6, 0, 12, 0, 0, 0], &flow));
        assert!(!condition_matches(&[6, 1, 12, 0, 0, 0], &flow));
        assert!(condition_matches(&[17, 0], &flow));
        flow.delegated_platform = Some(true);
        assert!(condition_matches(&[32, 0], &flow));
        assert!(!condition_matches(&[32, 1], &flow));
        flow.delegated_platform = Some(false);
        assert!(condition_matches(&[32, 1], &flow));
        flow.delegated_platform = None;
        let mut account = policy(&[PASS]);
        account.extend_from_slice(&[CONDITION, 5, 0, 0, 0, 4, 0, b'a', b'c', 0]);
        assert_eq!(policy_result(&account), Some((PASS, true)));
        assert!(!condition_matches(b"\x04\x00ac\0", &flow));
        let mut params = Vec::new();
        client_tlv(&mut params, 4, b"ac\0");
        apply_client_parameters(&mut flow, &params);
        assert!(condition_matches(b"\x04\x00ac\0", &flow));
        assert!(!condition_matches(b"\x04\x01ac\0", &flow));
        flow.socket_flow = false;
        assert!(!condition_matches(b"\x04\x00ac\0", &flow));
        assert!(prefix_matches(flow.remote.unwrap().ip, Ipv4Addr::new(192, 0, 2, 0).into(), 24));
        assert!(!prefix_matches(flow.remote.unwrap().ip, Ipv4Addr::new(192, 0, 3, 0).into(), 24));
        assert!(prefix_matches(Ipv6Addr::LOCALHOST.into(), Ipv6Addr::UNSPECIFIED.into(), 0));
        assert!(!prefix_matches(Ipv6Addr::LOCALHOST.into(), Ipv6Addr::UNSPECIFIED.into(), 128));
    }

    #[test]
    fn domain_conditions_respect_label_boundaries_and_exact_flags() {
        assert!(domain_matches(b"api.Example.com.", b"*.example.com\0", false));
        assert!(!domain_matches(b"notexample.com", b"example.com", false));
        assert!(!domain_matches(b"api.example.com", b"example.com", true));
        assert!(domain_matches(b"EXAMPLE.COM", b"example.com", true));
        assert!(!domain_matches(b"", b"example.com", false));
        let mut domain = policy(&[3]);
        domain.extend_from_slice(&[CONDITION, 4, 0, 0, 0, 3, 0, b'a', 0]);
        assert_eq!(policy_result(&domain), Some((3, true)));
        assert_eq!(policy_result(&policy(&[19; 65])), Some((19, true)));
    }

    fn client_tlv(out: &mut Vec<u8>, kind: u8, value: &[u8]) {
        out.push(kind);
        out.extend_from_slice(&(value.len() as u32).to_ne_bytes());
        out.extend_from_slice(value);
    }

    #[test]
    fn client_parameters_match_non_flow_policy_conditions() {
        let mut flow = Flow {
            pid: 12,
            uid: 501,
            real_uid: 501,
            uuid: [7; 16],
            path: [0; 512],
            protocol: None,
            socket_flow: false,
            delegated_platform: None,
            bound: None,
            bound_flags: [0; 3],
            has_client: true,
            client_flags: 0,
            local: None,
            remote: None,
            domain: [0; 253],
            account: None,
        };
        let mut address = [0; 28];
        address[..8].copy_from_slice(&[16, 2, 1, 187, 192, 0, 2, 8]);
        let mut packed_address = vec![32];
        packed_address.extend_from_slice(&address);
        let mut params = Vec::new();
        client_tlv(&mut params, 3, b"api.example.com\0");
        client_tlv(&mut params, 9, b"utun4\0");
        client_tlv(&mut params, 11, &6u16.to_ne_bytes());
        client_tlv(&mut params, 12, &packed_address);
        client_tlv(&mut params, 201, &address);
        client_tlv(&mut params, 250, &4u32.to_ne_bytes());
        apply_client_parameters(&mut flow, &params);
        assert_eq!(flow.local, flow.remote);
        assert_eq!(flow.remote.unwrap().port, 443);
        assert_eq!(flow.client_flags, 4);
        assert!(condition_matches(&[3, 0, b'e', b'x', b'a', b'm', b'p', b'l', b'e', b'.', b'c', b'o', b'm'], &flow));
        assert!(condition_matches(&[9, 0, b'u', b't', b'u', b'n', b'4'], &flow));
        let mut protocol = vec![11, 0];
        protocol.extend_from_slice(&6u16.to_ne_bytes());
        assert!(condition_matches(&protocol, &flow));
        let mut remote = vec![13, 0];
        remote.extend_from_slice(&packed_address);
        assert!(condition_matches(&remote, &flow));
        remote[0] = 21;
        assert!(!condition_matches(&remote, &flow));
    }

    #[test]
    fn truncated_client_parameters_do_not_overread() {
        let mut flow = Flow {
            pid: 12,
            uid: 501,
            real_uid: 501,
            uuid: [0; 16],
            path: [0; 512],
            protocol: None,
            socket_flow: false,
            delegated_platform: None,
            bound: None,
            bound_flags: [0; 3],
            has_client: true,
            client_flags: 0,
            local: None,
            remote: None,
            domain: [0; 253],
            account: None,
        };
        apply_client_parameters(&mut flow, &[11, 255, 255, 255, 255, 6]);
        assert!(flow.protocol.is_none());
        assert!(!condition_matches(&[11, 1, 6, 0], &flow));
        assert!(!condition_matches(&[3, 1, b'a'], &flow));
    }
}
