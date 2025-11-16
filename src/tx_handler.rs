use std::{path::PathBuf, str::FromStr};

use ethers::{
    core::types::H256,
    providers::{Http, Middleware, Provider, ProviderError},
    types::{H160, TransactionReceipt, U256},
};
use lazy_static::lazy_static;
use thiserror::Error;
use tokio::{
    select,
    sync::{broadcast, mpsc},
    task::{self, JoinError},
    time::{Duration, sleep},
};
use tracing::{debug, error, info, instrument, warn};
use uuid::Uuid;

use crate::{
    CircuitBreakerEvent,
    api::TradeSide,
    config::{BLOCK_CONFIRMATIONS, DB_PATH, RPC_URL},
    db,
};

lazy_static! {
// ERC-20 Transfer event signature
static ref TRANSFER_EVENT_SIGNATURE: H256 =
        H256::from_slice (&hex::decode("ddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef").unwrap());
}

/// Contains the information to settle the order
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CexOrderEvent {
    /// CEX user id
    pub user: Uuid,
    /// Trade type: BUY | SELL
    pub side: TradeSide,
    /// uAsset bough or sold
    pub token: String,
    /// stable token
    pub pair_token: String,
    /// Amount in wei
    pub token_amount: u64,
    /// Amount in wei
    pub pair_token_amount: u64,
    /// transaction that settles the order on chain
    pub transaction_hash: String,
}

#[derive(Debug, Error)]
#[error(transparent)]
#[non_exhaustive]
pub enum TxHandlerError {
    #[error("broadcast receive error")]
    BroadcastReceive(#[from] broadcast::error::RecvError),

    #[error("broadcast send error")]
    BroadcastSend(#[from] broadcast::error::SendError<CircuitBreakerEvent>),

    #[error("channel send error")]
    Send(#[from] mpsc::error::SendError<u32>),

    #[error("task join error")]
    Join(#[from] JoinError),

    #[error("url parse error")]
    UrlParse(#[from] url::ParseError),

    #[error("hex parse error")]
    HexParse(#[from] rustc_hex::FromHexError),

    #[error("RPC node connection provider error")]
    RpcConnection(#[from] ProviderError),

    #[error("ack receiver dropped before response could be sent")]
    AckSend,

    #[error("TxHandler error")]
    Reason(String),

    #[error("Database error")]
    Database(#[from] rusqlite::Error),
}

/// Order handling with simple re-org protection
///
/// Once transaction received enough confirmations it is settled
/// and subsequently persisted in the CEX RDB.
///
/// NOTE: there should be a limit on trials here if after the re-org in case tx is dropped
/// Currently the handler would loop indefinitely (it should however not overflow the stack thanks to the recursive call pinning)
#[instrument(skip_all)]
async fn handle_order(order: CexOrderEvent) -> Result<(), TxHandlerError> {
    let transaction_hash: H256 = order.transaction_hash.parse()?;

    info!("Waiting for a {transaction_hash} receipt");

    let provider = Provider::<Http>::try_from(RPC_URL)?;

    let receipt = loop {
        match provider.get_transaction_receipt(transaction_hash).await? {
            Some(r) => break r,
            None => {
                info!("Tx {transaction_hash} is pending...");
                sleep(Duration::from_secs(3)).await;
            }
        }
    };

    info!(message = "Received tx receipt", ?receipt);

    let tx_block = receipt
        .block_number
        .ok_or_else(|| TxHandlerError::Reason("No block number".to_string()))?;
    let tx_block_hash = receipt
        .block_hash
        .ok_or_else(|| TxHandlerError::Reason("No block hash".to_string()))?;

    info!("tx {transaction_hash} included in block {tx_block}");

    loop {
        let latest_block = provider.get_block_number().await?;

        if latest_block >= tx_block + BLOCK_CONFIRMATIONS {
            let canonical_block = provider.get_block(tx_block).await?.ok_or_else(|| {
                TxHandlerError::Reason("Block at tx height no longer exists".to_string())
            })?;

            if canonical_block.hash != Some(tx_block_hash) {
                warn!("Block re-org detected, waiting for the tx {transaction_hash} again");
                // wait until this tx is mined again
                return Box::pin(handle_order(order)).await;
            }

            info!(
                "Tx {transaction_hash} confirmed with {} confirmations.",
                BLOCK_CONFIRMATIONS
            );
            if let Some(transfer_event) = parse_transfer_event(receipt).await {
                info!(message = "Decoded Transfer event", event = ?transfer_event);
            }
            settle_order(order).await?;

            return Ok(());
        }

        info!(
            "Got {} out of {} confirmations",
            latest_block - tx_block,
            BLOCK_CONFIRMATIONS
        );

        // TODO: sleep block prod time on Base (or less)
        sleep(Duration::from_secs(3)).await;
    }
}

/// Settles the order
///
/// order is settled using parameters passed from the original Universal API OrderResponse
/// at this point the transaction should be mined and received enough confirmations to be considered final
/// no other deep re-org protection exists at this point
#[instrument(skip_all)]
async fn settle_order(
    order: CexOrderEvent,
    // transfer_event: TransferEvent,
) -> Result<(), TxHandlerError> {
    let CexOrderEvent {
        side,
        user,
        token,
        token_amount,
        pair_token,
        pair_token_amount,
        ..
    } = &order;

    // let TransferEvent { amount, .. } = transfer_event;
    // let transacted_amount: u64 = amount.as_u64();

    info!(message = "Settling the order", ?order);

    let connection = db::init(&PathBuf::from_str(DB_PATH).expect("not a valid DB path"))?;

    let mut user = db::query_user(&connection, user.to_string())?;

    match (side, token.as_str(), pair_token.as_str()) {
        // Buy uSOL for USDC
        (TradeSide::Buy, "SOL", "USDC") => {
            user.balance_sol += token_amount;
            user.balance_usdc -= pair_token_amount;
            db::upsert_user(&connection, &user)?;
            Ok(())
        }
        // Sell uSOL for USDC
        (TradeSide::Sell, "SOL", "USDC") => {
            user.balance_usdc += pair_token_amount;
            user.balance_sol -= token_amount;
            db::upsert_user(&connection, &user)?;
            Ok(())
        }
        _ => Err(TxHandlerError::Reason(String::from(
            "Unsupported token pair",
        ))),
    }
}

#[allow(dead_code)]
#[derive(Debug, Default, Clone)]
pub struct TransferEvent {
    pub to: H160,
    pub amount: U256,
}

async fn parse_transfer_event(receipt: TransactionReceipt) -> Option<TransferEvent> {
    // Parse ERC-20 transfer from logs
    for log in receipt.logs {
        info!("Contract address: {:?}", log.address);

        if let Some(topic) = log.topics.first() {
            if *topic == *TRANSFER_EVENT_SIGNATURE {
                info!("Event topic matches Transfer event signature");

                // Parse `to` address (topic[2])
                if let Some(to_topic) = log.topics.get(2) {
                    let to = H160::from_slice(&to_topic.as_bytes()[12..]);

                    // Parse `amount` (data block)
                    if !log.data.0.is_empty() {
                        let amount = U256::from_big_endian(&log.data.0);

                        return Some(TransferEvent { to, amount });
                    }
                }
            }
        }
    }

    None
}

pub struct CexOrderHandler;

impl CexOrderHandler {
    #[instrument(skip_all)]
    pub async fn run(
        mut cex_order_receiver: mpsc::Receiver<CexOrderEvent>,
        _circuit_breaker_sender: broadcast::Sender<CircuitBreakerEvent>,
        mut circuit_breaker_receiver: broadcast::Receiver<CircuitBreakerEvent>,
    ) -> Result<CircuitBreakerEvent, TxHandlerError> {
        info!("Starting TxHandler");

        loop {
            debug!("Ping");

            select! {
                cb_event = circuit_breaker_receiver.recv() => {
                    warn!("Exiting due to a circuit breaker event {cb_event:?}");
                    return Ok(cb_event?);
                },

                Some(order) = cex_order_receiver.recv() => {
                    info!(message = "Received CEX order for settlement", ?order);

                    // spawn non-blocking task to release the tx handler for more
                    task::spawn(async move {
                        match handle_order(order.clone()).await {
                            Ok(_) => info!("Order with tx hash {} handled succesfully", &order.transaction_hash),
                            Err(why) => error!("Error when handling tx with hash {}: {why:?}", &order.transaction_hash),
                        }
                    });

                }
            }
        }
    }
}
