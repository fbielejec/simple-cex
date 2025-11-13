use std::collections::BTreeMap;

use ethabi::encode;
use ethers::{
    types::{
        H160, U256,
        transaction::eip712::{EIP712Domain, Eip712, Eip712DomainType, Eip712Error, encode_data},
    },
    utils::keccak256,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    api::{QuoteResponse, TradeSide},
    config::{CHAIN_ID, PERMIT2_ADDRESS, REACTOR_ADDRESS, SOL_TOKEN_ADDRESS, USDC_TOKEN_ADDRESS},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenAmount {
    pub token: H160,
    pub amount: U256,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DutchOutput {
    pub token: H160,
    pub start_amount: U256,
    pub end_amount: U256,
    pub recipient: H160,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DutchInput {
    pub token: H160,
    pub start_amount: U256,
    pub end_amount: U256,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DutchOrder {
    pub info: OrderInfo,
    pub decay_start_time: U256,
    pub decay_end_time: U256,
    pub exclusive_filler: H160,
    pub exclusivity_override_bps: U256,
    pub input: DutchInput,
    pub outputs: Vec<DutchOutput>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OrderInfo {
    pub reactor: H160,
    pub swapper: H160,
    pub nonce: U256,
    pub deadline: U256,
    pub additional_validation_contract: H160,
    pub additional_validation_data: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermitWitnessTransferFrom {
    pub permitted: TokenAmount,
    pub spender: H160,
    pub nonce: U256,
    pub deadline: U256,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EIP712TypedData {
    pub domain: EIP712Domain,
    pub types: BTreeMap<String, Vec<Eip712DomainType>>,
    pub primary_type: String,
    pub message: BTreeMap<String, serde_json::Value>,
}

pub struct DutchOrderBuilder {
    #[allow(dead_code)]
    chain_id: u64,
    reactor: H160,
    #[allow(dead_code)]
    permit2: H160,
    deadline: Option<U256>,
    decay_start_time: Option<U256>,
    decay_end_time: Option<U256>,
    nonce: Option<U256>,
    input: Option<DutchInput>,
    outputs: Vec<DutchOutput>,
    swapper: Option<H160>,
    exclusive_filler: Option<H160>,
    exclusivity_override_bps: Option<U256>,
}

impl DutchOrderBuilder {
    pub fn new(chain_id: u64, reactor: H160, permit2: H160) -> Self {
        Self {
            chain_id,
            reactor,
            permit2,
            deadline: None,
            decay_start_time: None,
            decay_end_time: None,
            nonce: None,
            input: None,
            outputs: Vec::new(),
            swapper: None,
            exclusive_filler: None,
            exclusivity_override_bps: Some(U256::zero()),
        }
    }

    pub fn deadline(mut self, deadline: U256) -> Self {
        self.deadline = Some(deadline);
        self
    }

    pub fn decay_start_time(mut self, start_time: U256) -> Self {
        self.decay_start_time = Some(start_time);
        self
    }

    pub fn decay_end_time(mut self, end_time: U256) -> Self {
        self.decay_end_time = Some(end_time);
        self
    }

    pub fn nonce(mut self, nonce: U256) -> Self {
        self.nonce = Some(nonce);
        self
    }

    pub fn input(mut self, input: DutchInput) -> Self {
        self.input = Some(input);
        self
    }

    pub fn output(mut self, output: DutchOutput) -> Self {
        self.outputs.push(output);
        self
    }

    pub fn swapper(mut self, swapper: H160) -> Self {
        self.swapper = Some(swapper);
        self
    }

    pub fn exclusive_filler(mut self, filler: H160, override_bps: U256) -> Self {
        self.exclusive_filler = Some(filler);
        self.exclusivity_override_bps = Some(override_bps);
        self
    }

    pub fn build(self) -> DutchOrder {
        let deadline = self.deadline.expect("Deadline must be set");
        let decay_start_time = self.decay_start_time.expect("Decay start time must be set");
        let decay_end_time = self.decay_end_time.expect("Decay end time must be set");
        let nonce = self.nonce.expect("Nonce must be set");
        let input = self.input.expect("Input must be set");
        let swapper = self.swapper.expect("Swapper must be set");
        let exclusive_filler = self.exclusive_filler.expect("Exclusive filler must be set");
        let exclusivity_override_bps = self
            .exclusivity_override_bps
            .expect("Exclusivity override bps must be set");

        DutchOrder {
            info: OrderInfo {
                reactor: self.reactor,
                swapper,
                nonce,
                deadline,
                additional_validation_contract: H160::zero(),
                additional_validation_data: Vec::new(),
            },
            decay_start_time,
            decay_end_time,
            exclusive_filler,
            exclusivity_override_bps,
            input,
            outputs: self.outputs,
        }
    }
}

#[derive(Debug, Error)]
#[error(transparent)]
#[non_exhaustive]
pub enum DutchOrderError {
    #[error("JSON error")]
    Json(#[from] serde_json::Error),

    #[error("hex encode/decode error")]
    Hex(#[from] rustc_hex::FromHexError),

    #[error("From decimal string")]
    DecStr(#[from] ethabi::ethereum_types::FromDecStrErr),

    #[error("Custom error")]
    Reason(String),
}

/// Given a quote repsonse generates a UniswapX DutchOrder serialized according to the EIP-712 standard
pub fn generate_typed_data(
    quote_response: &QuoteResponse,
) -> Result<EIP712TypedData, DutchOrderError> {
    let QuoteResponse {
        quote,
        merchant_address,
        deadline,
        relayer_nonce,
        ..
    } = quote_response;

    // Parse addresses
    let user_address: H160 = quote.user_address.parse()?;
    let merchant_address: H160 = merchant_address.parse()?;

    // Parse token addresses
    let sol_token: H160 = SOL_TOKEN_ADDRESS.parse()?;
    let usdc_token: H160 = USDC_TOKEN_ADDRESS.parse()?;

    // Parse amounts
    let token_amount = U256::from_dec_str(
        quote
            .token_amount
            .as_ref()
            .ok_or(DutchOrderError::Reason("Missing token amount".to_string()))?,
    )?;
    let pair_token_amount = U256::from_dec_str(quote.pair_token_amount.as_ref().ok_or(
        DutchOrderError::Reason("Missing pair token amount".to_string()),
    )?)?;

    // Parse deadline
    let deadline = U256::from_dec_str(deadline)?;

    // Create builder
    let builder =
        DutchOrderBuilder::new(CHAIN_ID, REACTOR_ADDRESS.parse()?, PERMIT2_ADDRESS.parse()?);

    // Determine input and output based on side
    let (input_token, input_amount, output_token, output_amount) = if quote.side == TradeSide::Buy {
        // Buying SOL with USDC: input is USDC, output is SOL
        (usdc_token, pair_token_amount, sol_token, token_amount)
    } else {
        // Selling SOL for USDC: input is SOL, output is USDC
        (sol_token, token_amount, usdc_token, pair_token_amount)
    };

    // Build the order
    let order = builder
        .deadline(deadline)
        .decay_end_time(deadline)
        .decay_start_time(deadline - U256::from(100)) // 100 seconds before deadline
        .nonce(U256::from(*relayer_nonce))
        .input(DutchInput {
            token: input_token,
            start_amount: input_amount,
            end_amount: input_amount, // For simplicity, same as start amount
        })
        .output(DutchOutput {
            token: output_token,
            start_amount: output_amount,
            end_amount: output_amount, // For simplicity, same as start amount
            recipient: user_address,
        })
        .swapper(user_address)
        .exclusive_filler(merchant_address, U256::zero())
        .build();

    // Create PermitWitnessTransferFrom message
    let permitted = TokenAmount {
        token: order.input.token,
        amount: order.input.start_amount,
    };

    let permit_message = PermitWitnessTransferFrom {
        permitted,
        spender: order.info.reactor,
        nonce: order.info.nonce,
        deadline: order.info.deadline,
    };

    // Create EIP-712 domain
    let domain = EIP712Domain {
        name: Some("Permit2".to_string()),
        version: Some("1".to_string()),
        chain_id: Some(U256::from(CHAIN_ID)),
        verifying_contract: Some(PERMIT2_ADDRESS.parse()?),
        salt: None,
    };

    // Define types for EIP-712
    let mut types: BTreeMap<String, Vec<Eip712DomainType>> = BTreeMap::new();

    let permit_types = vec![
        Eip712DomainType {
            name: "permitted".to_string(),
            r#type: "TokenPermissions".to_string(),
        },
        Eip712DomainType {
            name: "spender".to_string(),
            r#type: "address".to_string(),
        },
        Eip712DomainType {
            name: "nonce".to_string(),
            r#type: "uint256".to_string(),
        },
        Eip712DomainType {
            name: "deadline".to_string(),
            r#type: "uint256".to_string(),
        },
    ];

    let token_permissions_types = vec![
        Eip712DomainType {
            name: "token".to_string(),
            r#type: "address".to_string(),
        },
        Eip712DomainType {
            name: "amount".to_string(),
            r#type: "uint256".to_string(),
        },
    ];

    let eip712_domain_types = vec![
        Eip712DomainType {
            name: "name".to_string(),
            r#type: "string".to_string(),
        },
        Eip712DomainType {
            name: "version".to_string(),
            r#type: "string".to_string(),
        },
        Eip712DomainType {
            name: "chainId".to_string(),
            r#type: "uint256".to_string(),
        },
        Eip712DomainType {
            name: "verifyingContract".to_string(),
            r#type: "address".to_string(),
        },
    ];

    types.insert("PermitWitnessTransferFrom".to_string(), permit_types);
    types.insert("TokenPermissions".to_string(), token_permissions_types);
    types.insert("EIP712Domain".to_string(), eip712_domain_types);

    // Create message values
    let mut message = BTreeMap::new();
    message.insert(
        "permitted".to_string(),
        serde_json::to_value(&permit_message.permitted)?,
    );
    message.insert(
        "spender".to_string(),
        serde_json::to_value(permit_message.spender)?,
    );
    message.insert(
        "nonce".to_string(),
        serde_json::to_value(permit_message.nonce)?,
    );
    message.insert(
        "deadline".to_string(),
        serde_json::to_value(permit_message.deadline)?,
    );

    Ok(EIP712TypedData {
        domain,
        types,
        primary_type: "PermitWitnessTransferFrom".to_string(),
        message,
    })
}

impl Eip712 for EIP712TypedData {
    type Error = Eip712Error;

    fn domain(&self) -> Result<EIP712Domain, Self::Error> {
        Ok(self.domain.clone())
    }

    fn type_hash() -> Result<[u8; 32], Self::Error> {
        Err(Eip712Error::Message("dynamic type".to_string()))
    }

    fn struct_hash(&self) -> Result<[u8; 32], Self::Error> {
        let tokens = encode_data(
            &self.primary_type,
            &serde_json::Value::Object(serde_json::Map::from_iter(self.message.clone())),
            &self.types,
        )?;
        Ok(keccak256(encode(&tokens)))
    }
}
