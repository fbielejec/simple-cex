use std::{convert::Infallible, path::PathBuf, str::FromStr};

use ethers::types::transaction::eip712::Eip712;
use lazy_static::lazy_static;
use prometheus::{Encoder, IntCounter, Registry};
use reqwest::Client;
#[cfg(not(feature = "dev"))]
use reqwest::Url;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::{broadcast, mpsc};
use tracing::{error, info, instrument, warn};
use uuid::Uuid;
use warp::{Filter, http::StatusCode, reply::Json};

use crate::{
    CircuitBreakerEvent,
    config::{DB_PATH, SIGNING_KEY, WALLET_ADDRESS},
    db,
    dutch_order::generate_typed_data,
    signature::sign_message,
    tx_handler::CexOrderEvent,
};

lazy_static! {
    static ref REGISTRY: Registry = Registry::new();

    // basic counter of requests
    pub static ref POST_ORDER_REQUEST_COUNTER: IntCounter =
        IntCounter::new("incoming_requests", "Incoming Requests").expect("metric can be created");
}

#[derive(Serialize)]
struct ErrorMessage {
    code: u16,
    message: String,
}

#[derive(Debug, Error)]
#[error(transparent)]
#[non_exhaustive]
#[allow(clippy::large_enum_variant)]
pub enum ServerError {
    #[error("channel broadcast send error")]
    Broadcast(#[from] broadcast::error::SendError<OrderRequest>),

    #[error("broadcast receive error")]
    BroadcastReceive(#[from] broadcast::error::RecvError),

    #[error("broadcast send error")]
    BroadcastSend(#[from] broadcast::error::SendError<CircuitBreakerEvent>),

    #[error("Database error")]
    Database(#[from] rusqlite::Error),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TradeSide {
    #[serde(rename = "BUY")]
    Buy,
    #[serde(rename = "SELL")]
    Sell,
}

/// Simple CEX order
///
/// authenticates `user` if the UUID is in the database
/// no other form of authentication is checked at the moment
///
/// Currently only USDC <-> SOL orders are supported
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Order {
    /// CEX user id
    pub user: Uuid,
    /// Trade type: BUY | SELL
    #[serde(rename = "type")]
    pub side: TradeSide,
    /// uAsset token (e.g. "SOL")
    pub token: String,
    /// Stable token (e.g. "USDC")
    pub pair_token: String,
    /// Amount in wei
    pub pair_token_amount: Option<u64>,
    /// Amount in wei
    pub token_amount: Option<u64>,
}

/// Universal API `QuoteRequest`
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct QuoteRequest {
    /// Trade type: BUY | SELL
    #[serde(rename = "type")]
    pub side: TradeSide,
    /// The uAsset being bought or sold (e.g. uSOL)
    pub token: String,
    /// Amount in wei
    pub token_amount: Option<String>,
    /// The stable asset used for the trade (e.g., USDC)
    pub pair_token: String,
    /// Amount in wei
    pub pair_token_amount: Option<String>,
    /// Optional params
    pub slippage_bips: Option<u32>,
    /// Blockchain name (e.g., BASE)
    pub blockchain: String,
    /// The wallet address initiating the trade.
    pub user_address: String,
}

/// Universal API `Quote`
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct QuoteResponse {
    pub id: Option<String>,
    pub deadline: String,
    pub merchant_address: String,
    pub merchant_id: String,
    pub gas_fee_nominal: String,
    pub gas_fee_dollars: u32,
    pub relayer_nonce: u64,
    pub mode: String,
    #[serde(flatten)]
    pub quote: QuoteRequest,
}

/// Universal API `OrderRequest`
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct OrderRequest {
    #[serde(flatten)]
    pub quote: QuoteResponse,
    pub signature: String,
}

/// Universal API `OrderResponse`
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct OrderResponse {
    pub order_id: String,
    pub transaction_hash: String,
    pub transaction_hash_2: Option<String>,
    pub relay_destination_hash: Option<String>,
}

#[derive(Debug, Error)]
#[error(transparent)]
#[non_exhaustive]
pub enum UniversalAPIError {
    #[cfg(not(feature = "dev"))]
    #[error("API call error")]
    Reason(String),
}

pub struct UniversalAPI {
    #[allow(dead_code)]
    http_client: Client,
    #[allow(dead_code)]
    base_url: String,
}

impl UniversalAPI {
    pub fn new(api_key: Option<String>, base_url: Option<String>) -> Self {
        let base_url = match (api_key.as_ref(), base_url.as_ref()) {
            (Some(_), None) => "https://relayer.universal.xyz/api".to_string(),
            (Some(_), Some(custom)) => custom.clone(),
            (None, None) => "https://app.universal.xyz/api/v1".to_string(),
            (None, Some(custom)) => custom.clone(),
        };

        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static("application/json"),
        );

        if let Some(key) = api_key {
            headers.insert(
                reqwest::header::AUTHORIZATION,
                format!("Bearer {}", key).parse().unwrap(),
            );
        }

        let client = Client::builder()
            .default_headers(headers)
            .build()
            .expect("Failed to create HTTP client");

        Self {
            http_client: client,
            base_url,
        }
    }

    /// Universal API POST /quote
    ///
    /// https://docs.universal.xyz/docs/developers/integrate-the-universal-api#requesting-a-quote
    #[cfg(not(feature = "dev"))]
    #[instrument(skip_all)]
    pub async fn get_quote(&self, body: &QuoteRequest) -> Result<QuoteResponse, UniversalAPIError> {
        info!(quote_request = ?body);
        let url = Url::parse(&format!("{}/quote", self.base_url))
            .map_err(|why| UniversalAPIError::Reason(why.to_string()))?;
        let response = self
            .http_client
            .post(url)
            .json(body)
            .send()
            .await
            .map_err(|why| UniversalAPIError::Reason(why.to_string()))?;

        let status = response.status();
        if !status.is_success() {
            let why = response
                .text()
                .await
                .map_err(|why| UniversalAPIError::Reason(why.to_string()))?;
            return Err(UniversalAPIError::Reason(why));
        }

        let quote = response
            .json::<QuoteResponse>()
            .await
            .map_err(|why| UniversalAPIError::Reason(why.to_string()))?;

        Ok(quote)
    }

    /// Universal API POST /quote
    ///
    /// https://docs.universal.xyz/docs/developers/integrate-the-universal-api#requesting-a-quote
    #[cfg(feature = "dev")]
    #[instrument(skip_all)]
    pub async fn get_quote(&self, body: &QuoteRequest) -> Result<QuoteResponse, UniversalAPIError> {
        info!(quote_request = ?body);
        Ok(QuoteResponse {
            id: None,
            deadline: "1763038121".to_string(),
            merchant_address: "0xfDC5a256305e0911346E1524f0eEDD57f3695DdF".to_string(),
            merchant_id: "83c9fcf2-5d8e-45bc-b918-ddde3e49a406".to_string(),
            gas_fee_nominal: "0".to_string(),
            gas_fee_dollars: 0,
            relayer_nonce: 6153610031077913,
            mode: "DIRECT".to_string(),
            quote: QuoteRequest {
                side: body.side.clone(),
                token: body.token.clone(),
                token_amount: match &body.token_amount {
                    Some(token_amount) => Some(token_amount.to_string()),
                    None => Some("63399781852876810".to_string()),
                },
                pair_token: body.pair_token.clone(),
                pair_token_amount: match &body.pair_token_amount {
                    Some(pair_token_amount) => Some(pair_token_amount.to_string()),
                    None => Some("10000000".to_string()),
                },
                slippage_bips: Some(20),
                blockchain: "BASE".to_string(),
                user_address: "0x1c6748e331af29c2c760cb2ac79fe73c71739022".to_string(),
            },
        })
    }

    /// Universal API POST /order
    ///
    /// https://docs.universal.xyz/docs/developers/integrate-the-universal-api#submitting-an-order
    #[cfg(feature = "dev")]
    #[instrument(skip_all)]
    pub async fn post_order(
        &self,
        _body: &OrderRequest,
    ) -> Result<OrderResponse, UniversalAPIError> {
        info!(order_request = ?_body);
        Ok(OrderResponse {
            order_id: "6effa0d7-53c0-4a88-b3ab-fe597f9bb8b1".to_string(),
            transaction_hash: "0xda8241ae184f4f38cf9b2c382792c54cf03fceedb6864421e93cc94edd345461"
                .to_string(),
            transaction_hash_2: None,
            relay_destination_hash: None,
        })
    }

    /// Universal API POST /order
    ///
    /// https://docs.universal.xyz/docs/developers/integrate-the-universal-api#submitting-an-order
    #[cfg(not(feature = "dev"))]
    #[instrument(skip_all)]
    pub async fn post_order(
        &self,
        body: &OrderRequest,
    ) -> Result<OrderResponse, UniversalAPIError> {
        info!(order_request = ?body);

        let url = Url::parse(&format!("{}/order", self.base_url)).unwrap();

        let response = self.http_client.post(url).json(body).send().await.unwrap();

        let status = response.status();
        if !status.is_success() {
            let why = response
                .text()
                .await
                .map_err(|why| UniversalAPIError::Reason(why.to_string()))?;
            return Err(UniversalAPIError::Reason(why));
        }

        let order = response.json::<OrderResponse>().await.unwrap();
        Ok(order)
    }
}

fn register_metrics() {
    // Register metrics
    REGISTRY
        .register(Box::new(POST_ORDER_REQUEST_COUNTER.clone()))
        .unwrap();
}

pub struct Server;

impl Server {
    pub async fn run(
        cex_order_sender: mpsc::Sender<CexOrderEvent>,
        circuit_breaker_sender: broadcast::Sender<CircuitBreakerEvent>,
        mut circuit_breaker_receiver: broadcast::Receiver<CircuitBreakerEvent>,
    ) -> Result<CircuitBreakerEvent, ServerError> {
        info!("Starting server");

        register_metrics();

        let shutdown_signal = async move {
            let _ = circuit_breaker_receiver.recv().await;
            warn!("Server received a shutdown signal");
        };

        let metrics_route = warp::path!("metrics").and_then(metrics_handler);

        let routes = post_order(cex_order_sender, circuit_breaker_sender)
            .or(get_user())
            .or(metrics_route);

        warp::serve(routes)
            .bind(([127, 0, 0, 1], 3030))
            .await
            .graceful(shutdown_signal)
            .run()
            .await;

        Ok(CircuitBreakerEvent::ApiExit)
    }
}

#[instrument]
async fn metrics_handler() -> Result<impl warp::Reply, warp::Rejection> {
    let encoder = prometheus::TextEncoder::new();

    let mut buffer = Vec::new();
    if let Err(e) = encoder.encode(&REGISTRY.gather(), &mut buffer) {
        eprintln!("could not encode custom metrics: {}", e);
    };
    let mut res = match String::from_utf8(buffer.clone()) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("custom metrics could not be from_utf8'd: {}", e);
            String::default()
        }
    };
    buffer.clear();

    let mut buffer = Vec::new();
    if let Err(e) = encoder.encode(&prometheus::gather(), &mut buffer) {
        eprintln!("could not encode prometheus metrics: {}", e);
    };
    let res_custom = match String::from_utf8(buffer.clone()) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("prometheus metrics could not be from_utf8'd: {}", e);
            String::default()
        }
    };
    buffer.clear();

    res.push_str(&res_custom);
    Ok(res)
}

/// GET /users/:id
///
/// Queries the RDB for the user
#[instrument]
fn get_user() -> impl Filter<Extract = impl warp::Reply, Error = warp::Rejection> + Clone {
    warp::path!("user" / Uuid)
        .and(warp::get())
        .and_then(|user_id: Uuid| async move {
            match db::init(&PathBuf::from_str(DB_PATH).expect("not a valid DB path")) {
                Ok(db_connection) => match db::query_user(&db_connection, user_id.to_string()) {
                    Ok(user) => {
                        info!(?user);
                        Ok::<warp::reply::WithStatus<Json>, Infallible>(warp::reply::with_status(
                            warp::reply::json(&user),
                            warp::http::StatusCode::OK,
                        ))
                    }
                    Err(why) => {
                        warn!(message = "User query failed",
                              error = ?why);
                        Ok(warp::reply::with_status(
                            warp::reply::json(&format!("No user with id {} exists", &user_id)),
                            warp::http::StatusCode::NO_CONTENT,
                        ))
                    }
                },

                Err(why) => {
                    error!(message = "Cannot create database connection",
                           error = ?why);
                    let code = StatusCode::INTERNAL_SERVER_ERROR;
                    Ok(warp::reply::with_status(
                        warp::reply::json(&ErrorMessage {
                            code: code.as_u16(),
                            // TODO: bad to leak it
                            message: why.to_string(),
                        }),
                        code,
                    ))
                }
            }
        })
}

/// POST /order
///
/// NOTE: there is no authorization other then checking if the user exists in the db
#[instrument(skip_all)]
fn post_order(
    // metrics: MetricsContext,
    cex_order_sender: mpsc::Sender<CexOrderEvent>,
    circuit_breaker_sender: broadcast::Sender<CircuitBreakerEvent>,
) -> impl Filter<Extract = impl warp::Reply, Error = warp::Rejection> + Clone {
    // POST_ORDER_REQUEST_COUNTER.inc();
    warp::path("order")
        .and(warp::post())
        .and(warp::body::json())
        .and(with_order_sender(cex_order_sender))
        .and(with_circuit_breaker_sender(circuit_breaker_sender))
        .and(with_signing_key(SIGNING_KEY.to_string()))
        .and_then(do_post_order)
}

#[instrument(skip_all)]
pub async fn do_post_order(
    order: Order,
    cex_order_sender: mpsc::Sender<CexOrderEvent>,
    _circuit_breaker_sender: broadcast::Sender<CircuitBreakerEvent>,
    signing_key: String,
) -> Result<impl warp::Reply, Infallible> {
    info!(message = "received POST order", ?order);
    POST_ORDER_REQUEST_COUNTER.inc();

    let error_response = |why: Box<dyn std::error::Error>| {
        let code = StatusCode::INTERNAL_SERVER_ERROR;
        warp::reply::with_status(
            warp::reply::json(&ErrorMessage {
                code: code.as_u16(),
                // TODO: bad to leak it
                message: why.to_string(),
            }),
            code,
        )
    };

    // circuit_breaker_sender
    //     .send(CircuitBreakerEvent::ShutdownSignal)
    //     .expect("can send signal");

    // NOTE: for simplicity we accept only the amount from the actual request
    let Order {
        user,
        side,
        token,
        token_amount,
        pair_token,
        pair_token_amount,
        ..
    } = order;

    // simple authentication - check if user is in the DB
    match db::init(&PathBuf::from_str(DB_PATH).expect("not a valid DB path")) {
        Ok(connection) => {
            match db::query_user(&connection, user.to_string()) {
                Ok(user) => info!(message = "User {} authenticated", user.id),
                Err(_) => {
                    let code = StatusCode::UNAUTHORIZED;
                    return Ok(warp::reply::with_status(
                        warp::reply::json(&ErrorMessage {
                            code: code.as_u16(),
                            message: "user does not exist".to_string(),
                        }),
                        code,
                    ));
                }
            };

            // TODO: validate if user has enough funds
        }
        Err(why) => return Ok(error_response(Box::new(why))),
    };

    let quote_request = QuoteRequest {
        side,       // buying / selling
        token,      // SOL
        pair_token, // for USDC
        pair_token_amount: pair_token_amount.map(|inner| inner.to_string()),
        token_amount: token_amount.map(|inner| inner.to_string()),
        blockchain: "BASE".to_string(), // on BASE
        slippage_bips: Some(20),
        user_address: WALLET_ADDRESS.to_string(),
    };

    info!(message = "Requesting a quote", req = ?quote_request);

    let api = UniversalAPI::new(None, None);

    match api.get_quote(&quote_request).await {
        Ok(quote_response) => {
            info!(message = "Received quote response", ?quote_response);

            // Generate EIP712 typed data for signing
            match generate_typed_data(&quote_response) {
                Ok(typed_data) => {
                    info!(message = "Generated EIP-712 wrapped DutchOrder for signing",
                          order = ?typed_data);

                    match typed_data.encode_eip712() {
                        Ok(hashed_order) => {
                            info!("Hashed DutchOrder : {}", hex::encode(hashed_order));

                            match sign_message(&hashed_order, &signing_key) {
                                Ok(signature) => {
                                    let order_request = OrderRequest {
                                        quote: quote_response.clone(),
                                        signature: signature.signature,
                                    };

                                    // send order
                                    match api.post_order(&order_request).await {
                                        Ok(order_response) => {
                                            info!(
                                                message = "Received order response",
                                                ?order_response
                                            );

                                            // TODO: handle errors with grace

                                            // cex_order is considered the final source of truth for the CEX DB persistance
                                            // note that we are using the response amount parameters and not the on-chain transaction value
                                            let cex_order = CexOrderEvent {
                                                user: order.user,
                                                side: quote_response.quote.side,
                                                token: quote_response.quote.token,
                                                pair_token: quote_response.quote.pair_token,
                                                token_amount: quote_response
                                                    .quote
                                                    .token_amount
                                                    .expect(
                                                        "Quote response should have token_amount",
                                                    )
                                                    .parse()
                                                    .expect("Cannot parse token_amount"),
                                                pair_token_amount: quote_response
                                                    .quote
                                                    .pair_token_amount
                                                    .expect(
                                                        "Quote response should have pair_token_amount",
                                                    )
                                                    .parse()
                                                    .expect("Cannot parse pair_token_amount"),
                                                transaction_hash: order_response
                                                    .clone()
                                                    .transaction_hash,
                                            };

                                            // send order on channel for async settlement in the handler
                                            match cex_order_sender.send(cex_order).await {
                                                Ok(_) => Ok(warp::reply::with_status(
                                                    warp::reply::json(&order_response),
                                                    warp::http::StatusCode::ACCEPTED,
                                                )),

                                                Err(why) => Ok(error_response(Box::new(why))),
                                            }
                                        }
                                        Err(why) => Ok(error_response(Box::new(why))),
                                    }
                                }
                                Err(why) => Ok(error_response(Box::new(why))),
                            }
                        }
                        Err(why) => Ok(error_response(Box::new(why))),
                    }
                }
                Err(why) => Ok(error_response(Box::new(why))),
            }
        }
        Err(why) => Ok(error_response(Box::new(why))),
    }
}

// API decorators

fn with_order_sender(
    cex_order_sender: mpsc::Sender<CexOrderEvent>,
) -> impl Filter<Extract = (mpsc::Sender<CexOrderEvent>,), Error = Infallible> + Clone {
    warp::any().map(move || cex_order_sender.clone())
}

fn with_circuit_breaker_sender(
    circuit_breaker_sender: broadcast::Sender<CircuitBreakerEvent>,
) -> impl Filter<Extract = (broadcast::Sender<CircuitBreakerEvent>,), Error = Infallible> + Clone {
    warp::any().map(move || circuit_breaker_sender.clone())
}

fn with_signing_key(key: String) -> impl Filter<Extract = (String,), Error = Infallible> + Clone {
    warp::any().map(move || key.clone())
}
