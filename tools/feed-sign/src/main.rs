//! Signs Freshet's self-update feed.
//!
//!   feed-sign keygen                 new key pair (keep the secret out of the repo)
//!   feed-sign sign releases.win.json writes releases.win.json.sig
//!   feed-sign public                 prints the public key of FRESHET_FEED_KEY
//!   feed-sign verify releases.win.json <public>  checks releases.win.json.sig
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
        ["public"] => {
            let Some(pair) = secret_key() else { return ExitCode::FAILURE };
            println!("{}", to_hex(pair.public_key().as_ref()));
            ExitCode::SUCCESS
        }
        ["sign", file] => {
            let Some(pair) = secret_key() else { return ExitCode::FAILURE };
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
        ["verify", file, public] => {
            let checked = std::fs::read(file).map_err(|e| e.to_string()).and_then(|feed| {
                let sig = std::fs::read_to_string(format!("{file}.sig")).map_err(|e| e.to_string())?;
                verify(&feed, sig.trim(), Some(public)).map_err(|e| e.to_string())
            });
            match checked {
                Ok(()) => {
                    println!("verified {file}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{file}: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("usage: feed-sign keygen | feed-sign public | feed-sign sign <releases.win.json> | feed-sign verify <releases.win.json> <public key>");
            ExitCode::FAILURE
        }
    }
}

/// The release key from FRESHET_FEED_KEY: 64 hex digits (a 32-byte ed25519 seed).
fn secret_key() -> Option<Ed25519KeyPair> {
    let seed = std::env::var("FRESHET_FEED_KEY").ok().and_then(|k| from_hex(k.trim())).filter(|k| k.len() == 32);
    if seed.is_none() {
        eprintln!("FRESHET_FEED_KEY is missing or not a 32-byte hex seed");
    }
    seed.map(|s| Ed25519KeyPair::from_seed_unchecked(&s).expect("32-byte seed"))
}
