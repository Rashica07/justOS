//! What a web client needs above HTTP: a cookie jar ([`cookies`]) and the
//! text encoding of a page ([`charset`]).

#![no_std]

extern crate alloc;

pub mod charset;
pub mod cookies;
