//! Shared helpers for unit tests: signed test transactions (the test keys of
//! the TypeScript suite) and a fake upstream node.

use std::sync::{Arc, Mutex};

use alloy_consensus::{SignableTransaction, TxEip1559, TxEip2930, TxEnvelope, TxLegacy};
use alloy_eips::eip2718::Encodable2718;
use alloy_eips::eip2930::{AccessList, AccessListItem};
use alloy_primitives::{Address, B256, Bytes, TxKind, U256, hex, keccak256};
use alloy_signer::SignerSync;
use alloy_signer_local::PrivateKeySigner;
use axum::Router;
use axum::routing::post;
use serde_json::{Value, json};

use crate::config::DbLocation;
use crate::storage::Storage;

/// account 2 of the dev mnemonic (`0x70997970…79C8`)
pub const TEST_PRIVATE_KEY: &str =
    "0x59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d";
pub const TEST_ADDRESS: &str = "0x70997970c51812dc3a010c7d01b50e0d17dc79c8";
pub const TEST_RECIPIENT: &str = "0x3c44cdddb6a900fa2b585dd299e03d12fa4293bc";
pub const CHAIN_ID: u64 = 31337;

pub fn gwei(n: f64) -> u128 {
    (n * 1e9).round() as u128
}

pub fn ether(n: f64) -> U256 {
    U256::from((n * 1e18).round() as u128)
}

/// Parameters of `createSignedTransaction` / `createSignedEIP2930Transaction`.
#[derive(Clone)]
pub struct TxParams {
    pub to: Option<&'static str>,
    pub value: U256,
    pub nonce: u64,
    pub gas_price: Option<u128>,
    pub max_fee_per_gas: Option<u128>,
    pub max_priority_fee_per_gas: Option<u128>,
    pub gas_limit: u64,
    pub data: Option<&'static str>,
    pub chain_id: u64,
    pub access_list: Option<Vec<(&'static str, Vec<&'static str>)>>,
}

impl Default for TxParams {
    fn default() -> Self {
        TxParams {
            to: Some(TEST_RECIPIENT),
            value: U256::ZERO,
            nonce: 0,
            gas_price: None,
            max_fee_per_gas: None,
            max_priority_fee_per_gas: None,
            gas_limit: 21000,
            data: None,
            chain_id: CHAIN_ID,
            access_list: None,
        }
    }
}

fn signer() -> PrivateKeySigner {
    TEST_PRIVATE_KEY.parse().unwrap()
}

fn kind(to: Option<&str>) -> TxKind {
    match to {
        Some(a) => TxKind::Call(a.parse::<Address>().unwrap()),
        None => TxKind::Create,
    }
}

fn input(data: Option<&str>) -> Bytes {
    data.map(|d| Bytes::from(hex::decode(d).unwrap()))
        .unwrap_or_default()
}

fn sign<T: SignableTransaction<alloy_primitives::Signature>>(tx: T) -> alloy_consensus::Signed<T> {
    let signature = signer().sign_hash_sync(&tx.signature_hash()).unwrap();
    tx.into_signed(signature)
}

fn encode(envelope: TxEnvelope) -> String {
    format!("0x{}", hex::encode(envelope.encoded_2718()))
}

/// Legacy (EIP-155) unless `max_fee_per_gas` is set (EIP-1559), as the
/// TypeScript `createSignedTransaction`.
pub fn signed_transaction(p: TxParams) -> String {
    if let Some(max_fee) = p.max_fee_per_gas {
        let tx = TxEip1559 {
            chain_id: p.chain_id,
            nonce: p.nonce,
            gas_limit: p.gas_limit,
            max_fee_per_gas: max_fee,
            max_priority_fee_per_gas: p.max_priority_fee_per_gas.unwrap_or(gwei(1.0)),
            to: kind(p.to),
            value: p.value,
            access_list: AccessList::default(),
            input: input(p.data),
        };
        encode(TxEnvelope::Eip1559(sign(tx)))
    } else {
        let tx = TxLegacy {
            chain_id: Some(p.chain_id),
            nonce: p.nonce,
            gas_price: p.gas_price.unwrap_or(gwei(1.0)),
            gas_limit: p.gas_limit,
            to: kind(p.to),
            value: p.value,
            input: input(p.data),
        };
        encode(TxEnvelope::Legacy(sign(tx)))
    }
}

/// As `createSignedEIP2930Transaction`.
pub fn signed_eip2930_transaction(p: TxParams) -> String {
    let access_list = AccessList(
        p.access_list
            .unwrap_or_default()
            .into_iter()
            .map(|(address, keys)| AccessListItem {
                address: address.parse().unwrap(),
                storage_keys: keys
                    .into_iter()
                    .map(|k| k.parse::<B256>().unwrap())
                    .collect(),
            })
            .collect(),
    );
    let tx = TxEip2930 {
        chain_id: p.chain_id,
        nonce: p.nonce,
        gas_price: p.gas_price.unwrap_or(gwei(1.0)),
        gas_limit: p.gas_limit,
        to: kind(p.to),
        value: p.value,
        access_list,
        input: input(p.data),
    };
    encode(TxEnvelope::Eip2930(sign(tx)))
}

pub async fn memory_storage() -> Storage {
    let s = Storage::open(&DbLocation::Memory).unwrap();
    s.setup().await.unwrap();
    s
}

/// A fake node: chain 31337 with a fixed genesis; accepts any raw
/// transaction (answering its hash) and records what it received.
#[derive(Clone, Default)]
pub struct FakeNode {
    pub url: String,
    pub received: Arc<Mutex<Vec<Value>>>,
    pub nonce: Arc<Mutex<u64>>,
}

impl FakeNode {
    pub async fn start() -> FakeNode {
        let node = FakeNode::default();
        let (received, nonce) = (node.received.clone(), node.nonce.clone());
        let app = Router::new().route(
            "/",
            post(move |axum::Json(req): axum::Json<Value>| {
                let (received, nonce) = (received.clone(), nonce.clone());
                async move {
                    received.lock().unwrap().push(req.clone());
                    let result = match req["method"].as_str().unwrap_or("") {
                        "eth_chainId" => json!("0x7a69"),
                        "eth_getBlockByNumber" => {
                            json!({"hash": format!("{:#x}", B256::repeat_byte(0xaa))})
                        }
                        "eth_sendRawTransaction" => {
                            let raw = hex::decode(req["params"][0].as_str().unwrap_or(""))
                                .unwrap_or_default();
                            json!(format!("{:#x}", keccak256(raw)))
                        }
                        "eth_getTransactionCount" => {
                            json!(format!("{:#x}", *nonce.lock().unwrap()))
                        }
                        "eth_blockNumber" => json!("0x1"),
                        _ => Value::Null,
                    };
                    axum::Json(json!({"jsonrpc": "2.0", "id": req["id"], "result": result}))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        FakeNode { url, ..node }
    }

    pub fn raw_transactions_received(&self) -> usize {
        self.received
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["method"] == "eth_sendRawTransaction")
            .count()
    }
}
