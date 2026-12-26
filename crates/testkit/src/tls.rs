//! One certificate authority for all fakes of this process, so that a client trusts them all
//! with one root.

use std::error::Error;
use std::io;
use std::sync::{Arc, OnceLock};

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::ServerConfig;
use rustls::crypto::ring;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

struct Authority {
    issuer: Issuer<'static, KeyPair>,
    root: Vec<u8>,
}

fn authority() -> Result<Authority, rcgen::Error> {
    let key = KeyPair::generate()?;
    let mut authority = CertificateParams::new(Vec::new())?;
    authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    // Its own name: OpenSSL takes a certificate whose issuer has its name for self-signed.
    let name = &mut authority.distinguished_name;
    name.push(DnType::CommonName, "authority of one test process");
    let root = authority.self_signed(&key)?.der().to_vec();
    let issuer = Issuer::new(authority, key);
    Ok(Authority { issuer, root })
}

/// The authority in DER, and a server that proves under it to be any of these hosts.
#[expect(
    deprecated,
    reason = "rustls prefers aws-lc-rs for its post-quantum key exchange; ring needs no C library build"
)]
pub(crate) fn server(hosts: &[&str]) -> io::Result<(Vec<u8>, Arc<ServerConfig>)> {
    static AUTHORITY: OnceLock<Result<Authority, rcgen::Error>> = OnceLock::new();
    let make = || -> Result<_, Box<dyn Error + Send + Sync>> {
        let Authority { issuer, root } = AUTHORITY.get_or_init(authority).as_ref()?;
        let key = KeyPair::generate()?;
        let hosts: Vec<String> = hosts.iter().map(|&host| host.to_owned()).collect();
        let certificate = CertificateParams::new(hosts)?.signed_by(&key, issuer)?;
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(vec![certificate.der().clone()], key)?;
        Ok((root.clone(), Arc::new(config)))
    };
    make().map_err(io::Error::other)
}
