// SPDX-License-Identifier: GPL-3.0-or-later
//! Unprivileged contexts for the software phone with no enrolled credentials.
//! The service has no access to host credentials and cannot verify device ownership.

use super::{
    chain, conforms, kIOReturnBadArgument, kIOReturnNoResources, kIOReturnNoSpace, kIOReturnUnsupported, set_prop,
    vstr, Node, Reader, ReplySpec,
};

const CLASS: &[u8] = b"AppleCredentialManager";
const LOCAL: &[u8] = b"OneiOSCredentialManager";
const UNMET: [u32; 6] = [0, 1, 1, 1, 4, 0];

pub(super) fn local(node: &Node) -> bool {
    node.cls == CLASS && node.name == LOCAL
}

pub(super) fn publish(nodes: &mut Vec<Node>) {
    if nodes.iter().any(|n| conforms(n, CLASS)) {
        return;
    }
    let Some(parent) = nodes.iter().position(|n| n.cls == b"IOResources") else { return };
    let Some(id) = nodes.iter().map(|n| n.id).max().and_then(|top| top.checked_add(1)) else { return };
    let mut node = Node {
        name: LOCAL.to_vec(),
        cls: CLASS.to_vec(),
        chain: chain(&[CLASS, b"IOService", b"IORegistryEntry", b"OSObject"]),
        id,
        planes: 1,
        parent: parent as i32,
        ..Default::default()
    };
    set_prop(&mut node.props, b"IOClass", vstr(CLASS));
    set_prop(&mut node.props, b"IOProviderClass", vstr(b"IOResources"));
    set_prop(&mut node.props, b"IOUserClientClass", vstr(b"AppleCredentialManagerUserClient"));
    let index = nodes.len() as i32;
    nodes[parent].children.push(index);
    nodes.push(node);
}

// The name of an empty context carries no authentication state. Never retain
// or log request bodies. Operations that would store credentials are unsupported.
fn command(input: &[u8]) -> Result<Vec<u8>, i32> {
    let Some((header, body)) = input.split_at_checked(8) else { return Err(kIOReturnBadArgument) };
    if &header[..4] != b"DRCS" || header[7] != 2 {
        return Err(kIOReturnBadArgument);
    }
    match header[4] {
        0x24 | 0x34 => {
            let mut reply = vec![0; 21];
            // SAFETY: the first 16 bytes of the reply hold a new opaque name.
            if unsafe { libc::getrandom(reply.as_mut_ptr().cast(), 16, 0) } != 16 {
                return Err(kIOReturnNoResources);
            }
            Ok(reply)
        }
        // Delete, remove credentials, or export the name of an empty context.
        0x02 | 0x06 | 0x09 | 0x13 if body.len() >= 16 => Ok(Vec::new()),
        0x03 => {
            let policy = body.get(16..).ok_or(kIOReturnBadArgument)?;
            let end = policy.iter().position(|&b| b == 0).ok_or(kIOReturnBadArgument)?;
            if !policy[..end].starts_with(b"DeviceOwnerAuthentication") {
                return Err(kIOReturnUnsupported);
            }
            Ok(UNMET.into_iter().flat_map(u32::to_le_bytes).collect())
        }
        _ => Err(kIOReturnUnsupported),
    }
}

pub(super) fn call(rd: &mut Reader, out: &mut ReplySpec) -> Result<(), i32> {
    // Synchronous IOConnect method with an inline request, no scalar inputs,
    // and the four address/size words set to zero. Validate before reading.
    const HEADER: usize = 5 * 4 + 4 * 8;
    if rd.left() < HEADER {
        return Err(kIOReturnBadArgument);
    }
    let selector = rd.u32();
    if rd.u32() != 0 {
        return Err(kIOReturnBadArgument);
    }
    let len = rd.u32() as usize;
    if len > 4096 || rd.left() != HEADER - 12 + len.next_multiple_of(4) {
        return Err(kIOReturnBadArgument);
    }
    // SAFETY: len bytes plus padding fit in the inline request, before the fixed tail.
    let input = unsafe { core::slice::from_raw_parts(rd.p_, len) };
    rd.p_ = rd.p_.wrapping_add(len.next_multiple_of(4));
    if rd.u64() != 0 || rd.u64() != 0 {
        return Err(kIOReturnBadArgument);
    }
    let capacity = rd.u32() as usize;
    let scalars = rd.u32();
    if rd.u64() != 0 || rd.u64() != 0 {
        return Err(kIOReturnBadArgument);
    }
    match selector {
        2 if input.is_empty() && scalars == 1 => out.method_output(&[], &[0], 0),
        0 if scalars == 0 => {
            let reply = command(input)?;
            if reply.len() > capacity {
                return Err(kIOReturnNoSpace);
            }
            out.method_output(&reply, &[], 0);
        }
        _ => return Err(kIOReturnUnsupported),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mig::Request;

    fn request(op: u8) -> Vec<u8> {
        vec![b'D', b'R', b'C', b'S', op, 0, 0, 2]
    }

    fn method(command: &[u8], cap: u32) -> Vec<u8> {
        let mut data = ReplySpec::default();
        data.u32(0);
        data.u32(0);
        data.inband(command);
        data.u64(0);
        data.u64(0);
        data.u32(cap);
        data.u32(0);
        data.u64(0);
        data.u64(0);
        data.payload
    }

    fn invoke(bytes: &[u8]) -> Result<Vec<u8>, i32> {
        let rq = Request { data: bytes.as_ptr(), data_size: bytes.len() as u32, ..Default::default() };
        let mut out = ReplySpec::default();
        call(&mut Reader::new(&rq), &mut out)?;
        Ok(out.payload)
    }

    #[test]
    fn only_publish_under_resources_once_and_preserve_existing_services() {
        let mut nodes = Vec::new();
        publish(&mut nodes);
        assert!(nodes.is_empty());
        nodes.push(Node { cls: b"IOResources".to_vec(), id: 41, ..Default::default() });
        publish(&mut nodes);
        publish(&mut nodes);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].children, [1]);
        assert_eq!(nodes[1].id, 42);
        assert!(local(&nodes[1]));
        nodes[1].name = CLASS.to_vec();
        publish(&mut nodes);
        assert_eq!(nodes.len(), 2);
        assert!(!local(&nodes[1]));
    }

    #[test]
    fn empty_context_never_authenticates_or_stores_a_credential() {
        let new = request(0x24);
        let body = method(&new, 21);
        let reply = invoke(&body).unwrap();
        assert_eq!(&reply[..4], &21u32.to_le_bytes());
        assert!(reply[4..20].iter().any(|&b| b != 0));
        assert_eq!(&reply[20..25], &[0; 5]);
        for len in 0..body.len() {
            assert!(invoke(&body[..len]).is_err());
        }
        assert_eq!(invoke(&method(&new, 20)), Err(kIOReturnNoSpace));
        let mut check = request(0x03);
        check.extend_from_slice(&reply[4..20]);
        check.extend_from_slice(b"DeviceOwnerAuthenticationWithBiometrics\0");
        let unmet = invoke(&method(&check, 24)).unwrap();
        assert_eq!(&unmet[4..8], &[0; 4]);
        assert_eq!(command(&check[..check.len() - 1]), Err(kIOReturnBadArgument));
        check[4] = 0x05;
        assert_eq!(command(&check), Err(kIOReturnUnsupported));
        check[7] = 0;
        assert_eq!(command(&check), Err(kIOReturnBadArgument));
    }
}
