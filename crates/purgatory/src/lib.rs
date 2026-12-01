//! purgatory: an Ethereum JSON-RPC proxy that holds `eth_sendRawTransaction`
//! transactions in a local mempool.

// Handlers return `Result<_, Response>`: an early HTTP answer is the error.
#![allow(clippy::result_large_err)]

pub mod admin;
pub mod api;
pub mod chain;
pub mod config;
pub mod cors;
pub mod health;
pub mod mempool;
pub mod rpc;
pub mod server;
pub mod storage;
pub mod time;
pub mod ui;
pub mod upstream;

#[cfg(test)]
pub(crate) mod test_support;
