//! Raw transaction decoding (`eth_sendRawTransaction`), with the field
//! semantics of the TypeScript decoder (viem's `parseTransaction`): a field
//! whose RLP value is empty (zero) counts as ABSENT, which decides the type
//! classification below.

use alloy_consensus::transaction::SignerRecoverable;
use alloy_consensus::{Transaction, TxEnvelope};
use alloy_eips::eip2718::Decodable2718;
use alloy_primitives::{U256, hex, keccak256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxType {
    Legacy,
    Eip2930,
    Eip1559,
}

impl TxType {
    pub fn as_str(self) -> &'static str {
        match self {
            TxType::Legacy => "legacy",
            TxType::Eip2930 => "eip2930",
            TxType::Eip1559 => "eip1559",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedTransaction {
    /// keccak256 of the raw bytes, `0x` lowercase
    pub hash: String,
    /// recovered sender, `0x` lowercase
    pub from: String,
    /// `None` for a contract creation
    pub to: Option<String>,
    pub nonce: u64,
    pub gas_price: Option<U256>,
    pub max_fee_per_gas: Option<U256>,
    pub max_priority_fee_per_gas: Option<U256>,
    pub gas_limit: U256,
    pub value: U256,
    /// `None` when empty
    pub data: Option<String>,
    /// `None` for a pre-EIP-155 legacy transaction
    pub chain_id: Option<u64>,
    pub tx_type: TxType,
}

impl DecodedTransaction {
    /// The price compared with the minimum and with replaced transactions:
    /// `maxFeePerGas`, else `gasPrice`, else 0.
    pub fn effective_gas_price(&self) -> U256 {
        self.max_fee_per_gas
            .or(self.gas_price)
            .unwrap_or(U256::ZERO)
    }
}

fn non_zero(v: u128) -> Option<U256> {
    (v != 0).then(|| U256::from(v))
}

/// Decode a raw signed transaction (`0x` hex of its EIP-2718 encoding).
pub fn decode_raw_transaction(raw: &str) -> Result<DecodedTransaction, String> {
    let bytes = hex::decode(raw).map_err(|e| format!("invalid hex: {e}"))?;
    let mut slice = bytes.as_slice();
    let envelope = TxEnvelope::decode_2718(&mut slice).map_err(|e| e.to_string())?;
    if !slice.is_empty() {
        return Err("trailing bytes after the transaction".into());
    }

    // The checks viem's parseTransaction makes beyond RLP decoding.
    if !matches!(envelope, TxEnvelope::Legacy(_)) && envelope.chain_id() == Some(0) {
        return Err("Chain ID \"0\" is invalid.".into());
    }
    if let Some(tip) = envelope.max_priority_fee_per_gas()
        && !matches!(envelope, TxEnvelope::Legacy(_) | TxEnvelope::Eip2930(_))
        && tip > envelope.max_fee_per_gas()
    {
        return Err(format!(
            "The provided tip (`maxPriorityFeePerGas` = {tip}) cannot be higher than the fee cap (`maxFeePerGas` = {}).",
            envelope.max_fee_per_gas()
        ));
    }

    let from = envelope
        .recover_signer_unchecked()
        .map_err(|e| e.to_string())?;

    // viem leaves zero fields out: `maxFeePerGas` present means eip1559
    // (4844 and 7702 envelopes included), else a non-empty access list means
    // eip2930, else legacy.
    let dynamic_fee = !matches!(envelope, TxEnvelope::Legacy(_) | TxEnvelope::Eip2930(_));
    let max_fee = if dynamic_fee {
        non_zero(envelope.max_fee_per_gas())
    } else {
        None
    };
    let legacy_gas_price = match &envelope {
        TxEnvelope::Legacy(tx) => non_zero(tx.tx().gas_price),
        TxEnvelope::Eip2930(tx) => non_zero(tx.tx().gas_price),
        _ => None,
    };
    let has_access_list = envelope.access_list().is_some_and(|l| !l.0.is_empty());

    let (tx_type, gas_price, max_fee_per_gas, max_priority_fee_per_gas) = if max_fee.is_some() {
        (
            TxType::Eip1559,
            None,
            max_fee,
            envelope.max_priority_fee_per_gas().and_then(non_zero),
        )
    } else if has_access_list {
        (
            TxType::Eip2930,
            Some(legacy_gas_price.unwrap_or(U256::ZERO)),
            None,
            None,
        )
    } else {
        (
            TxType::Legacy,
            Some(legacy_gas_price.unwrap_or(U256::ZERO)),
            None,
            None,
        )
    };

    let input = envelope.input();
    Ok(DecodedTransaction {
        hash: format!("{:#x}", keccak256(&bytes)),
        from: format!("{from:#x}"),
        to: envelope.to().map(|a| format!("{a:#x}")),
        nonce: envelope.nonce(),
        gas_price,
        max_fee_per_gas,
        max_priority_fee_per_gas,
        gas_limit: U256::from(envelope.gas_limit()),
        value: envelope.value(),
        data: (!input.is_empty()).then(|| format!("0x{}", hex::encode(input))),
        chain_id: envelope.chain_id().filter(|id| *id > 0),
        tx_type,
    })
}

/// Basic validity, with the TypeScript messages.
pub fn validate_transaction(tx: &DecodedTransaction) -> Result<(), String> {
    if tx.from.is_empty() {
        return Err("Invalid signature: cannot recover sender".into());
    }
    if tx.gas_limit.is_zero() {
        return Err("Invalid gas limit".into());
    }
    // nonces and gas prices are unsigned: "Invalid nonce" and "Invalid gas
    // price" cannot happen here.
    Ok(())
}

#[cfg(test)]
mod tests;
