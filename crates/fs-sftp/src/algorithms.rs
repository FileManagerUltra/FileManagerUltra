//! Which SSH algorithms we offer, strongest first. In SSH the client's order decides.
//!
//! Key exchange: post-quantum hybrids, then NIST P-384/P-521 and large finite-field groups,
//! and Curve25519 last (US agencies and NIST, 2026-12-30: move away from curves under 384
//! bits). Host keys follow the same idea, but a server that is already trusted is asked for
//! the key type on file first, so it never looks like its key changed.

use std::borrow::Cow;

use russh::keys::ssh_key::{Algorithm, EcdsaCurve, HashAlg};
use russh::{Preferred, kex};

const POST_QUANTUM: [kex::Name; 5] = [
    kex::MLKEM768X25519_SHA256,
    kex::MLKEM1024NISTP384_SHA384,
    kex::MLKEM768NISTP256_SHA256,
    kex::SNTRUP761X25519_SHA512,
    kex::SNTRUP761X25519_SHA512_OPENSSH,
];

const CLASSICAL: [kex::Name; 10] = [
    kex::ECDH_SHA2_NISTP384,
    kex::ECDH_SHA2_NISTP521,
    kex::DH_G16_SHA512,
    kex::DH_G18_SHA512,
    kex::DH_G17_SHA512,
    kex::DH_G15_SHA512,
    kex::DH_GEX_SHA256,
    kex::DH_G14_SHA256,
    kex::CURVE25519,
    kex::CURVE25519_PRE_RFC_8731,
];

/// Not algorithms: they announce extensions and strict key exchange (the Terrapin fix).
const MARKERS: [kex::Name; 4] = [
    kex::EXTENSION_SUPPORT_AS_CLIENT,
    kex::EXTENSION_SUPPORT_AS_SERVER,
    kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT,
    kex::EXTENSION_OPENSSH_STRICT_KEX_AS_SERVER,
];

/// Whether `name` is a key exchange that holds against a quantum computer. Unknown names
/// count as not.
pub(crate) fn is_post_quantum(name: &str) -> bool {
    POST_QUANTUM.iter().any(|k| k.as_ref() == name)
}

/// Whether the server proved its identity with a SHA-1 signature.
pub(crate) fn is_outdated_signature(key: &Algorithm) -> bool {
    matches!(key, Algorithm::Rsa { hash: None } | Algorithm::Dsa)
}

fn host_keys() -> Vec<Algorithm> {
    let ecdsa = |curve| Algorithm::Ecdsa { curve };
    vec![
        Algorithm::MlDsa87P384,
        Algorithm::MlDsa44Ed25519,
        ecdsa(EcdsaCurve::NistP384),
        ecdsa(EcdsaCurve::NistP521),
        Algorithm::Rsa {
            hash: Some(HashAlg::Sha512),
        },
        Algorithm::Rsa {
            hash: Some(HashAlg::Sha256),
        },
        Algorithm::Ed25519,
        ecdsa(EcdsaCurve::NistP256),
        Algorithm::Rsa { hash: None },
    ]
}

/// What to offer. `saved` is the key type on file for this server, if it is trusted.
pub(crate) fn preferred(saved: Option<&str>, require_post_quantum: bool) -> Preferred {
    let mut names = POST_QUANTUM.to_vec();
    if !require_post_quantum {
        names.extend(CLASSICAL);
    }
    names.extend(MARKERS);

    // An RSA key is stored as `ssh-rsa` whatever it signed with, so this moves every RSA
    // variant, keeping the strongest first.
    let is_saved = |a: &Algorithm| match a {
        Algorithm::Rsa { .. } => saved == Some("ssh-rsa"),
        other => saved == Some(other.as_str()),
    };
    let (mut keys, rest): (Vec<_>, Vec<_>) = host_keys().into_iter().partition(is_saved);
    keys.extend(rest);

    Preferred {
        kex: Cow::Owned(names),
        key: Cow::Owned(keys),
        ..Preferred::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(p: &Preferred) -> Vec<&str> {
        p.kex.iter().map(AsRef::as_ref).collect()
    }

    #[test]
    fn post_quantum_comes_first_and_curve25519_last() {
        let p = preferred(None, false);
        let names = names(&p);
        let at = |n: &str| names.iter().position(|x| *x == n).unwrap();
        assert_eq!(names[0], "mlkem768x25519-sha256");
        assert!(at("sntrup761x25519-sha512@openssh.com") < at("ecdh-sha2-nistp384"));
        assert!(at("ecdh-sha2-nistp384") < at("curve25519-sha256"));
        assert!(at("diffie-hellman-group16-sha512") < at("curve25519-sha256"));
        assert!(!names.iter().any(|n| n.ends_with("-sha1")));
    }

    #[test]
    fn the_markers_of_the_library_are_all_kept() {
        for require in [false, true] {
            let p = preferred(None, require);
            let ours = names(&p);
            for name in Preferred::DEFAULT.kex.iter().map(AsRef::as_ref) {
                if name.starts_with("ext-info") || name.starts_with("kex-strict") {
                    assert!(ours.contains(&name), "{name}");
                }
            }
        }
    }

    /// Fails when a russh update adds a key exchange. Put it in `POST_QUANTUM` or
    /// `CLASSICAL`, or here with the reason we do not offer it.
    #[test]
    fn every_key_exchange_of_the_library_is_offered_or_left_out_on_purpose() {
        const NOT_OFFERED: [(kex::Name, &str); 5] = [
            (kex::DH_G1_SHA1, "SHA-1 and a 1024-bit group"),
            (kex::DH_G14_SHA1, "SHA-1"),
            (kex::DH_GEX_SHA1, "SHA-1"),
            (
                kex::ECDH_SHA2_NISTP256,
                "curve under 384 bits; Curve25519 is the fallback",
            ),
            (kex::NONE, "no encryption keys at all"),
        ];
        let p = preferred(None, false);
        let offered = names(&p);
        let library: Vec<&str> = kex::ALL_KEX_ALGORITHMS.iter().map(|k| k.as_ref()).collect();
        for name in &library {
            let left_out = NOT_OFFERED.iter().any(|(k, _)| k.as_ref() == *name);
            assert!(
                offered.contains(name) != left_out,
                "{name}: russh supports it; offer it or list it in NOT_OFFERED, not both"
            );
        }
        for name in POST_QUANTUM.iter().chain(&CLASSICAL).map(AsRef::as_ref) {
            assert!(library.contains(&name), "{name} is not built into russh");
        }
    }

    /// Fails when a russh update adds a host key type to its defaults: give it a place in
    /// `host_keys`.
    #[test]
    fn every_default_host_key_type_of_the_library_is_offered() {
        let ours = host_keys();
        for key in Preferred::DEFAULT.key.iter() {
            assert!(ours.contains(key), "{key:?} is missing from host_keys()");
        }
    }

    #[test]
    fn requiring_post_quantum_leaves_no_other_method() {
        let p = preferred(None, true);
        for name in names(&p) {
            assert!(
                is_post_quantum(name)
                    || name.starts_with("ext-info")
                    || name.starts_with("kex-strict"),
                "{name}"
            );
        }
    }

    #[test]
    fn unknown_names_are_not_post_quantum() {
        assert!(is_post_quantum("mlkem768x25519-sha256"));
        assert!(!is_post_quantum("curve25519-sha256"));
        assert!(!is_post_quantum("mlkem-something-new"));
        assert!(!is_post_quantum(""));
    }

    #[test]
    fn a_trusted_server_is_asked_for_its_own_key_type_first() {
        let first = |saved| preferred(saved, false).key.first().cloned().unwrap();
        assert_eq!(first(None), Algorithm::MlDsa87P384);
        assert_eq!(first(Some("ssh-ed25519")), Algorithm::Ed25519);
        assert_eq!(
            first(Some("ecdsa-sha2-nistp256")),
            Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP256
            }
        );
        assert_eq!(first(Some("made-up")), Algorithm::MlDsa87P384);

        let rsa = preferred(Some("ssh-rsa"), false).key;
        assert_eq!(
            rsa.get(..3).unwrap(),
            [
                Algorithm::Rsa {
                    hash: Some(HashAlg::Sha512)
                },
                Algorithm::Rsa {
                    hash: Some(HashAlg::Sha256)
                },
                Algorithm::Rsa { hash: None },
            ]
        );
    }

    #[test]
    fn sha1_signatures_are_the_last_choice_for_a_new_server() {
        let keys = preferred(None, false).key;
        assert!(is_outdated_signature(keys.last().unwrap()));
        assert_eq!(keys.iter().filter(|k| is_outdated_signature(k)).count(), 1);
        assert!(!keys.contains(&Algorithm::Dsa));
    }
}
