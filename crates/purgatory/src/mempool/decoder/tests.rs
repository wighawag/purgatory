//! Port of `packages/server/test/mempool/decoder.test.ts`.

use super::*;
use crate::test_support::*;

fn legacy(nonce: u64, gas_price: f64) -> TxParams {
    TxParams {
        value: ether(1.0),
        nonce,
        gas_price: Some(gwei(gas_price)),
        ..Default::default()
    }
}

fn eip1559() -> TxParams {
    TxParams {
        value: ether(1.0),
        max_fee_per_gas: Some(gwei(20.0)),
        max_priority_fee_per_gas: Some(gwei(2.0)),
        ..Default::default()
    }
}

fn u(n: u128) -> U256 {
    U256::from(n)
}

// === decodeRawTransaction ===

#[test]
fn decodes_legacy_transaction() {
    let decoded = decode_raw_transaction(&signed_transaction(legacy(0, 10.0))).unwrap();
    assert_eq!(decoded.tx_type, TxType::Legacy);
    assert_eq!(decoded.from, TEST_ADDRESS);
    assert_eq!(decoded.to.as_deref(), Some(TEST_RECIPIENT));
    assert_eq!(decoded.value, ether(1.0));
    assert_eq!(decoded.gas_price, Some(u(gwei(10.0))));
    assert_eq!(decoded.nonce, 0);
    assert_eq!(decoded.hash.len(), 66);
    assert!(decoded.hash.starts_with("0x"));
    assert_eq!(decoded.hash, decoded.hash.to_lowercase());
    assert_eq!(decoded.chain_id, Some(31337));
}

#[test]
fn decodes_eip1559_transaction() {
    let decoded = decode_raw_transaction(&signed_transaction(eip1559())).unwrap();
    assert_eq!(decoded.tx_type, TxType::Eip1559);
    assert_eq!(decoded.max_fee_per_gas, Some(u(gwei(20.0))));
    assert_eq!(decoded.max_priority_fee_per_gas, Some(u(gwei(2.0))));
    assert_eq!(decoded.gas_price, None);
    assert_eq!(decoded.from, TEST_ADDRESS);
}

#[test]
fn decodes_eip2930_transaction() {
    let raw = signed_eip2930_transaction(TxParams {
        value: ether(0.5),
        gas_price: Some(gwei(15.0)),
        access_list: Some(vec![(
            TEST_RECIPIENT,
            vec!["0x0000000000000000000000000000000000000000000000000000000000000001"],
        )]),
        ..Default::default()
    });
    let decoded = decode_raw_transaction(&raw).unwrap();
    assert_eq!(decoded.tx_type, TxType::Eip2930);
    assert_eq!(decoded.gas_price, Some(u(gwei(15.0))));
    assert_eq!(decoded.value, ether(0.5));
}

#[test]
fn decodes_contract_creation_transaction_no_to_address() {
    let bytecode = "0x6080604052602a60005534801561001557600080fd5b50";
    let raw = signed_transaction(TxParams {
        to: None,
        gas_price: Some(gwei(10.0)),
        gas_limit: 100_000,
        data: Some(bytecode),
        ..Default::default()
    });
    let decoded = decode_raw_transaction(&raw).unwrap();
    assert_eq!(decoded.to, None);
    assert_eq!(decoded.data.as_deref(), Some(bytecode));
}

#[test]
fn preserves_transaction_hash_correctly() {
    let raw = signed_transaction(legacy(5, 10.0));
    let decoded = decode_raw_transaction(&raw).unwrap();
    // keccak256 of the raw transaction
    let expected = format!(
        "{:#x}",
        alloy_primitives::keccak256(hex::decode(&raw).unwrap())
    );
    assert_eq!(decoded.hash, expected);
}

// === validateTransaction ===

#[test]
fn validates_a_valid_transaction() {
    let decoded = decode_raw_transaction(&signed_transaction(legacy(0, 10.0))).unwrap();
    assert_eq!(validate_transaction(&decoded), Ok(()));
}

#[test]
fn validates_a_valid_eip1559_transaction() {
    let decoded = decode_raw_transaction(&signed_transaction(eip1559())).unwrap();
    assert_eq!(validate_transaction(&decoded), Ok(()));
}

#[test]
fn rejects_transaction_with_zero_gas_limit() {
    let raw = signed_transaction(TxParams {
        gas_limit: 0,
        ..legacy(0, 10.0)
    });
    let decoded = decode_raw_transaction(&raw).unwrap();
    let error = validate_transaction(&decoded).unwrap_err();
    assert!(error.contains("gas limit"), "{error}");
}

// === getEffectiveGasPrice ===

#[test]
fn returns_gas_price_for_legacy_transaction() {
    let decoded = decode_raw_transaction(&signed_transaction(legacy(0, 10.0))).unwrap();
    assert_eq!(decoded.effective_gas_price(), u(gwei(10.0)));
}

#[test]
fn returns_max_fee_per_gas_for_eip1559_transaction() {
    let decoded = decode_raw_transaction(&signed_transaction(eip1559())).unwrap();
    assert_eq!(decoded.effective_gas_price(), u(gwei(20.0)));
}

#[test]
fn returns_gas_price_for_eip2930_transaction() {
    let raw = signed_eip2930_transaction(TxParams {
        value: ether(1.0),
        gas_price: Some(gwei(15.0)),
        ..Default::default()
    });
    let decoded = decode_raw_transaction(&raw).unwrap();
    assert_eq!(decoded.effective_gas_price(), u(gwei(15.0)));
}

// === beyond the TypeScript suite: viem's field semantics ===

#[test]
fn an_eip2930_transaction_without_access_list_is_classified_legacy_as_viem_does() {
    let raw = signed_eip2930_transaction(TxParams {
        gas_price: Some(gwei(15.0)),
        ..Default::default()
    });
    let decoded = decode_raw_transaction(&raw).unwrap();
    assert_eq!(decoded.tx_type, TxType::Legacy);
    assert_eq!(decoded.gas_price, Some(u(gwei(15.0))));
}

#[test]
fn empty_data_and_zero_value_are_absent() {
    let decoded = decode_raw_transaction(&signed_transaction(TxParams {
        gas_price: Some(gwei(1.0)),
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(decoded.data, None);
    assert_eq!(decoded.value, U256::ZERO);
}

#[test]
fn invalid_input_is_an_error() {
    assert!(decode_raw_transaction("0xinvalid").is_err());
    assert!(decode_raw_transaction("0x").is_err());
    assert!(decode_raw_transaction("0x00").is_err());
}

#[test]
fn a_tip_above_the_fee_cap_is_refused() {
    let raw = signed_transaction(TxParams {
        max_fee_per_gas: Some(gwei(1.0)),
        max_priority_fee_per_gas: Some(gwei(2.0)),
        ..Default::default()
    });
    assert!(decode_raw_transaction(&raw).is_err());
}
