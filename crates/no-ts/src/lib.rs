//! `derive(TS)` without ts-rs. The models derive `TS` for the panel's
//! TypeScript types, which only `just types` and the flake's checks make.
//! Every other build takes this derive in its place (`ccdash_core::TS`,
//! while the `ts` feature is off): it takes the same `#[ts(…)]`
//! attributes and emits nothing, so the models stay as they are written
//! and their crates compile without what ts-rs's derive expands to.

use proc_macro::TokenStream;

/// Stands in for ts-rs's `derive(TS)`: accepts the `#[ts(…)]` attributes
/// of the item and its fields, and implements nothing.
#[proc_macro_derive(TS, attributes(ts))]
pub fn ts(_item: TokenStream) -> TokenStream {
    TokenStream::new()
}
