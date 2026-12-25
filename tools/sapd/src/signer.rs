//! The SAP signer: assets + machine + initialize, then the setup handshake
//! with Apple (certificate GET + exchange POST), and finally `sign`. Port of
//! ipatool v2.7.0 `internal/sap/signer_local.go` (MIT), extended to drive
//! either the default macOS x86-64 CoreFP backend ([`Machine`]) or the Android
//! `arm64-v8a` CoreFP backend ([`AndroidSapMachine`]).

use crate::android_sap::{self, AndroidSapMachine};
use crate::assets;
use crate::engines::{self, Flavor};
use crate::machine::Machine;
use crate::protocol::SetupProtocol;
use anyhow::bail;
use std::path::Path;

#[derive(Clone)]
pub struct Config {
    pub setup_url: String,
    pub certificate_url: String,
    pub version: u32,
    pub hardware_id: Vec<u8>,
}

impl Config {
    /// The OneiOS defaults (the reference's `sap` config, with OneiOS's own
    /// hardware ID marker).
    pub fn oneios() -> Config {
        Config {
            setup_url: crate::SAP_SETUP_URL.to_string(),
            certificate_url: crate::SAP_CERTIFICATE_URL.to_string(),
            version: crate::SAP_VERSION,
            hardware_id: crate::SAP_HARDWARE_ID.to_vec(),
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

enum SapBackend {
    Macos(Machine),
    Android(AndroidSapMachine),
}

impl SapBackend {
    fn flavor(&self) -> Flavor {
        match self {
            SapBackend::Macos(_) => Flavor::Macos,
            SapBackend::Android(_) => Flavor::Android,
        }
    }

    fn initialize(&mut self, hardware_id: &[u8]) -> crate::Result<u64> {
        match self {
            SapBackend::Macos(m) => m.initialize(hardware_id),
            SapBackend::Android(m) => m.initialize(hardware_id),
        }
    }

    fn exchange(
        &mut self,
        version: u32,
        hardware_id: &[u8],
        context: u64,
        input: &[u8],
    ) -> crate::Result<(Vec<u8>, i32)> {
        match self {
            SapBackend::Macos(m) => m.exchange(version, hardware_id, context, input),
            SapBackend::Android(m) => m.exchange(version, hardware_id, context, input),
        }
    }

    fn sign(&mut self, context: u64, input: &[u8]) -> crate::Result<Vec<u8>> {
        match self {
            SapBackend::Macos(m) => m.sign(context, input),
            SapBackend::Android(m) => m.sign(context, input),
        }
    }

    fn teardown(&mut self, context: u64) -> crate::Result<()> {
        match self {
            SapBackend::Macos(m) => m.teardown(context),
            SapBackend::Android(m) => m.teardown(context),
        }
    }
}

fn has_cached_macos_assets(home_override: Option<&Path>) -> bool {
    let dir = assets::cache_directory(home_override);
    assets::required_files()
        .iter()
        .all(|spec| std::fs::metadata(dir.join(spec.name)).map(|m| m.len() == spec.size as u64).unwrap_or(false))
}

fn open_backend(home_override: Option<&Path>) -> crate::Result<SapBackend> {
    match android_sap::resolve_flavor()? {
        Flavor::Android => {
            let dir = engines::verify_android_engines(home_override)?;
            crate::service::log(&format!("sapd: using Android arm64 SAP engine ({})", dir.display()));
            Ok(SapBackend::Android(AndroidSapMachine::open(&dir)?))
        }
        Flavor::Macos => {
            if !has_cached_macos_assets(home_override) {
                if let Ok(dir) = engines::verify_android_engines(home_override) {
                    crate::service::log(&format!(
                        "sapd: macOS CoreFP cache absent; falling back to Android arm64 SAP engine ({})",
                        dir.display()
                    ));
                    return Ok(SapBackend::Android(AndroidSapMachine::open(&dir)?));
                }
            }
            match assets::load(home_override) {
                Ok(bundle) => Ok(SapBackend::Macos(Machine::open_owned(bundle)?)),
                Err(macos_err) => {
                    if let Ok(dir) = engines::verify_android_engines(home_override) {
                        crate::service::log(&format!(
                            "sapd: macOS CoreFP unavailable ({macos_err:#}); falling back to Android arm64 SAP engine \
                             ({})",
                            dir.display()
                        ));
                        return Ok(SapBackend::Android(AndroidSapMachine::open(&dir)?));
                    }
                    Err(macos_err)
                }
            }
        }
    }
}

pub struct Signer {
    backend: Option<SapBackend>,
    flavor: Flavor,
    context: u64,
    hardware: Vec<u8>,
    closed: bool,
}

impl Signer {
    /// Build the signer: fetch Apple's setup certificate first so offline retries
    /// fail in milliseconds without spinning up Unicorn, then load assets (or
    /// the staged Android arm64 `libCoreFP.so` + `libstoreapi.so` engine), start
    /// the machine, initialize the SAP session and complete the setup handshake.
    pub fn new(config: &Config, home_override: Option<std::path::PathBuf>) -> crate::Result<Signer> {
        config.validate()?;
        let _ = android_sap::resolve_flavor()?;
        let protocol = SetupProtocol;
        let certificate = protocol.certificate(&config.certificate_url)?;

        let mut backend = open_backend(home_override.as_deref())?;
        let context = backend.initialize(&config.hardware_id)?;

        let handshake = (|| -> crate::Result<()> {
            let (request, state) = backend.exchange(config.version, &config.hardware_id, context, &certificate)?;
            if state != 1 {
                bail!("SAP setup entered unexpected state {state}");
            }
            if request.is_empty() {
                bail!("SAP setup message is empty");
            }
            let reply = protocol.exchange(&config.setup_url, &request)?;
            let (_, state) = backend.exchange(config.version, &config.hardware_id, context, &reply)?;
            if state != 0 {
                bail!("SAP setup completed in unexpected state {state}");
            }
            Ok(())
        })();
        if let Err(err) = handshake {
            let _ = backend.teardown(context);
            return Err(err);
        }

        let flavor = backend.flavor();
        Ok(Signer { backend: Some(backend), flavor, context, hardware: config.hardware_id.clone(), closed: false })
    }

    /// The active SAP backend flavor (`macos` or `android`).
    pub fn flavor(&self) -> Flavor {
        self.flavor
    }

    /// Sign `input` with the SAP session; the signature Apple's software would
    /// make for these bytes.
    pub fn sign(&mut self, input: &[u8]) -> crate::Result<Vec<u8>> {
        if self.closed {
            bail!("SAP signer is closed");
        }
        let backend = self.backend.as_mut().ok_or_else(|| anyhow::anyhow!("SAP signer has no machine"))?;
        let signature = backend.sign(self.context, input)?;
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
        if let Some(mut backend) = self.backend.take() {
            let _ = backend.teardown(self.context);
            self.context = 0;
            drop(backend);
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
}
