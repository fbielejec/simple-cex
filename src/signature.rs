use ethers::{
    signers::{LocalWallet, WalletError},
    types::{H256, Signature},
};
use thiserror::Error;

#[derive(Debug, Error)]
#[error(transparent)]
#[non_exhaustive]
pub enum SignatureError {
    #[error("Wallet error")]
    Wallet(#[from] WalletError),
}

pub struct MessageSignature {
    /// hex encoded signature
    pub signature: String,
}

/// ECDSA signature using SECP256k1
pub fn sign_message(
    // usually a hash of the eip712 typed data
    message: &[u8; 32],
    private_key: &str,
) -> Result<MessageSignature, SignatureError> {
    let wallet: LocalWallet = private_key.parse()?;

    let signature: Signature = wallet.sign_hash(H256::from(message))?;

    Ok(MessageSignature {
        // TODO: verify if Universal API needs the 0x prefix
        signature: format!("0x{}", hex::encode(signature.to_vec())),
    })
}
