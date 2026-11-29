//! Signs Freshet's self-update feed.
//!
//!   feed-sign keygen                 new key pair (keep the secret out of the repo)
//!   feed-sign sign releases.win.json writes releases.win.json.sig
//!
//! `sign` takes the secret seed from FRESHET_FEED_KEY and, when
//! FRESHET_UPDATE_PUBKEY is set, checks the result against it so a release
//! can't go out signed with the wrong key.

use std::process::ExitCode;

use freshet_core::feed::{from_hex, to_hex, verify};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["keygen"] => {
            let mut seed = [0u8; 32];
            if SystemRandom::new().fill(&mut seed).is_err() {
                eprintln!("no system randomness");
                return ExitCode::FAILURE;
            }
            let pair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("32-byte seed");
            println!("public {}", to_hex(pair.public_key().as_ref()));
            println!("secret {}", to_hex(&seed));
            ExitCode::SUCCESS
        }
        ["sign", file] => {
            let Some(seed) = std::env::var("FRESHET_FEED_KEY").ok().and_then(|k| from_hex(&k)).filter(|k| k.len() == 32) else {
                eprintln!("FRESHET_FEED_KEY is missing or not a 32-byte hex seed");
                return ExitCode::FAILURE;
            };
            let pair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("32-byte seed");
            let feed = match std::fs::read(file) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("{file}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let sig = to_hex(pair.sign(&feed).as_ref());
            let public = std::env::var("FRESHET_UPDATE_PUBKEY").unwrap_or_else(|_| to_hex(pair.public_key().as_ref()));
            if let Err(e) = verify(&feed, &sig, Some(&public)) {
                eprintln!("the signing key does not match FRESHET_UPDATE_PUBKEY: {e}");
                return ExitCode::FAILURE;
            }
            if let Err(e) = std::fs::write(format!("{file}.sig"), &sig) {
                eprintln!("{file}.sig: {e}");
                return ExitCode::FAILURE;
            }
            println!("signed {file}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: feed-sign keygen | feed-sign sign <releases.win.json>");
            ExitCode::FAILURE
        }
    }
}
