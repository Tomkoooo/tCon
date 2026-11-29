//! Remote access (T-41 onwards). Nothing here listens on a socket yet: `auth` is the
//! tested core (keys, pairing, scopes, replay protection, audit log) that the listener
//! (T-42) and the relay (T-43) will build on. See `docs/remote-security.md`.
// Nothing calls this module until the listener ships.
#![allow(dead_code)]

pub mod auth;
