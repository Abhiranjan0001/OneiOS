//! The SAP signer: assets + machine + initialize, then the setup handshake
//! with Apple (certificate GET + exchange POST), and finally `sign`. Port of
//! ipatool v2.7.0 `internal/sap/signer_local.go` (MIT).

use crate::assets;
use crate::machine::Machine;
use crate::protocol::SetupProtocol;
use anyhow::bail;

#[derive(Clone)]
pub struct Config {
    pub setup_url: String,
    pub certificate_url: String,
    pub version: u32,
    pub hardware_id: Vec<u8>,
}

impl Config {
    /// The OneiOS defaults (the reference's `sap` config, with OneiOS's own
    /// hardware ID marker). The hardware ID may be overridden at runtime with
    /// `SAP_HARDWARE_ID_FILE` (a file of hex text) or `SAP_HARDWARE_ID_HEX`
    /// (hex inline) so the SAP machine's identity can match the device
    /// identity Apple's servers already know; any invalid input keeps the
    /// compiled-in marker. Ported from DenialOfGravity/ios-redfin
    /// (`phone/store/sapd/patch-hwid.py`), MIT, (c) 2026 dipa-studio.
    pub fn oneios() -> Config {
        let file = std::env::var("SAP_HARDWARE_ID_FILE").ok();
        let hex = std::env::var("SAP_HARDWARE_ID_HEX").ok();
        let (hardware_id, overridden) = match hardware_id_from(file.as_deref(), hex.as_deref()) {
            Some(parsed) => (parsed, true),
            None => (crate::SAP_HARDWARE_ID.to_vec(), false),
        };
        if overridden {
            eprintln!("sapd: using custom hardware_id ({} bytes)", hardware_id.len());
        }
        Config {
            setup_url: crate::SAP_SETUP_URL.to_string(),
            certificate_url: crate::SAP_CERTIFICATE_URL.to_string(),
            version: crate::SAP_VERSION,
            hardware_id,
        }
    }

    pub fn validate(&self) -> crate::Result<()> {
        if self.version != crate::SAP_VERSION {
            bail!("unsupported SAP version {}", self.version);
        }
        if self.hardware_id.is_empty() || self.hardware_id.len() > 20 {
            bail!("SAP hardware ID must contain between 1 and 20 bytes");
        }
        validate_endpoint("setup", &self.setup_url)?;
        validate_endpoint("certificate", &self.certificate_url)?;
        Ok(())
    }
}

fn validate_endpoint(label: &str, value: &str) -> crate::Result<()> {
    let parsed =
        url::Url::parse(value).map_err(|_| anyhow::anyhow!("SAP {label} URL must be an absolute HTTPS URL"))?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() || !parsed.username().is_empty() {
        bail!("SAP {label} URL must be an absolute HTTPS URL");
    }
    Ok(())
}

/// Parse even-length hex text (2..=40 characters, so at most 20 bytes) into the
/// hardware ID bytes. Anything else is `None` and the caller keeps its default.
fn parse_hardware_id_hex(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 || bytes.len() > 40 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// The runtime hardware ID override: the file's contents first, then the inline
/// hex; `None` (including an unreadable file) keeps the compiled-in marker.
fn hardware_id_from(file: Option<&str>, hex: Option<&str>) -> Option<Vec<u8>> {
    let text = file.and_then(|path| std::fs::read_to_string(path).ok()).or_else(|| hex.map(str::to_string))?;
    parse_hardware_id_hex(&text)
}

pub struct Signer {
    machine: Option<Machine>,
    context: u64,
    hardware: Vec<u8>,
    closed: bool,
}

impl Signer {
    /// Build the signer: fetch Apple's setup certificate first so offline retries
    /// fail in milliseconds without spinning up Unicorn, then load assets, start
    /// the machine, initialize the SAP session and complete the setup handshake.
    pub fn new(config: &Config, home_override: Option<std::path::PathBuf>) -> crate::Result<Signer> {
        config.validate()?;
        let protocol = SetupProtocol;
        let certificate = protocol.certificate(&config.certificate_url)?;

        let bundle = assets::load(home_override.as_deref())?;
        let mut machine = Machine::open_owned(bundle)?;
        let context = machine.initialize(&config.hardware_id)?;

        let (request, state) = machine.exchange(config.version, &config.hardware_id, context, &certificate)?;
        if state != 1 {
            bail!("SAP setup entered unexpected state {state}");
        }
        if request.is_empty() {
            bail!("SAP setup message is empty");
        }
        let reply = protocol.exchange(&config.setup_url, &request)?;
        let (_, state) = machine.exchange(config.version, &config.hardware_id, context, &reply)?;
        if state != 0 {
            bail!("SAP setup completed in unexpected state {state}");
        }

        Ok(Signer { machine: Some(machine), context, hardware: config.hardware_id.clone(), closed: false })
    }

    /// Sign `input` with the SAP session; the signature Apple's software would
    /// make for these bytes.
    pub fn sign(&mut self, input: &[u8]) -> crate::Result<Vec<u8>> {
        if self.closed {
            bail!("SAP signer is closed");
        }
        let machine = self.machine.as_mut().ok_or_else(|| anyhow::anyhow!("SAP signer has no machine"))?;
        let signature = machine.sign(self.context, input)?;
        if signature.is_empty() {
            bail!("sign Apple request: signature is empty");
        }
        Ok(signature)
    }

    /// Tear down the session and drop the machine.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Some(mut machine) = self.machine.take() {
            let _ = machine.teardown(self.context);
            self.context = 0;
            drop(machine);
        }
        for b in self.hardware.iter_mut() {
            *b = 0;
        }
    }
}

impl Drop for Signer {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_validation() {
        let mut c = Config::oneios();
        c.validate().unwrap();
        c.version = 210;
        assert!(c.validate().is_err());
        let c2 = Config { version: 200, hardware_id: vec![], ..Config::oneios() };
        assert!(c2.validate().is_err());
        let c3 = Config { setup_url: "/setup".into(), ..Config::oneios() };
        assert!(c3.validate().is_err());
        let c4 = Config { certificate_url: "http://x/cert".into(), ..Config::oneios() };
        assert!(c4.validate().is_err());
        let c5 = Config { setup_url: "https://user@x/setup".into(), ..Config::oneios() };
        assert!(c5.validate().is_err());
    }

    #[test]
    fn hardware_id_hex_parsing() {
        assert_eq!(parse_hardware_id_hex("024f4e45494f53"), Some(vec![0x02, b'O', b'N', b'E', b'I', b'O', b'S']));
        assert_eq!(parse_hardware_id_hex(" 024f "), Some(vec![0x02, 0x4f]));
        assert_eq!(parse_hardware_id_hex("ff"), Some(vec![0xff]));
        // odd length, non-hex, empty, and over 20 bytes all keep the default
        assert_eq!(parse_hardware_id_hex("024"), None);
        assert_eq!(parse_hardware_id_hex("zz"), None);
        assert_eq!(parse_hardware_id_hex(""), None);
        assert_eq!(parse_hardware_id_hex("00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff"), None);
        // the default marker itself round-trips
        let default = crate::SAP_HARDWARE_ID.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(parse_hardware_id_hex(&default), Some(crate::SAP_HARDWARE_ID.to_vec()));
    }

    #[test]
    fn hardware_id_override_fallback() {
        // no file, no hex -> the compiled-in marker
        assert_eq!(hardware_id_from(None, None), None);
        // an unreadable file falls through to the inline hex
        assert_eq!(hardware_id_from(Some("/nonexistent/sapd-hwid"), Some("02ff")), Some(vec![0x02, 0xff]));
        // the file wins when it reads
        let mut path = std::env::temp_dir();
        path.push(format!("sapd-hwid-test-{}", std::process::id()));
        std::fs::write(&path, "010203\n").unwrap();
        assert_eq!(hardware_id_from(Some(path.to_str().unwrap()), Some("ffff")), Some(vec![1, 2, 3]));
        std::fs::remove_file(&path).unwrap();
        // invalid hex in both keeps the default
        assert_eq!(hardware_id_from(Some("/nonexistent/sapd-hwid"), Some("nothex")), None);
    }
}
