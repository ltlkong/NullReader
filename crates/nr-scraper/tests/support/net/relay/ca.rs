use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair, KeyUsagePurpose};

/// A CA like the one `deploy/entrypoint.sh`'s `relay-ca` role makes: (certificate, key) PEM.
pub(crate) fn test_ca() -> (String, String) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "nullreader relay test CA");
    let cert = params.self_signed(&key).unwrap();
    (cert.pem(), key.serialize_pem())
}
