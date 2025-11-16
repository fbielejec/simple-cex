use std::{
    cmp::min,
    path::PathBuf,
    str::FromStr,
    time::{Duration, Instant},
};

use api::{Server, ServerError};
use clap::Parser;
use config::{Config, DB_PATH};
use db::User;
use futures::TryFutureExt;
use thiserror::Error;
use tokio::{
    sync::{broadcast, mpsc},
    task::{JoinError, JoinSet},
    time::sleep,
};
use tracing::{error, info, warn};
use tx_handler::{CexOrderEvent, CexOrderHandler, TxHandlerError};

mod api;
mod config;
mod db;
mod dutch_order;
mod signature;
mod telemetry;
mod tx_handler;

/// minimum amount of time we should run healthy to reset the backoff duration to the default value
const MINIMUM_TASK_LENGHT: Duration = Duration::from_millis(600000); // 10 minutes
/// starting backoff value
const DEFAULT_BACKOFF_DURATION: Duration = Duration::from_millis(2000); // 2 seconds
/// maximal backoff value
const MAX_BACKOFF_DURATION: Duration = Duration::from_millis(600000); // 10 minutes

#[derive(Debug, Error)]
#[error(transparent)]
#[non_exhaustive]
#[allow(clippy::large_enum_variant, clippy::result_large_err)]
pub enum SimpleCexError {
    #[error("Server error")]
    Server(#[from] ServerError),

    #[error("TxHandler error")]
    TxHandler(#[from] TxHandlerError),

    #[error("Task join error")]
    Join(#[from] JoinError),

    #[error("Database error")]
    Database(#[from] rusqlite::Error),
}

#[derive(Debug, Clone)]
pub enum CircuitBreakerEvent {
    ApiExit,
    ShutdownSignal,
}

async fn run(
    tasks: &mut JoinSet<Result<CircuitBreakerEvent, SimpleCexError>>,
    config: Config,
) -> Result<(), SimpleCexError> {
    info!("Booting components...");

    // create DB connection
    let connection = db::init(&PathBuf::from_str(DB_PATH).expect("not a valid DB path"))?;

    db::create_users_table(&connection)?;

    if cfg!(feature = "dev") {
        // NOTE: test user for dev purposes
        db::upsert_user(
            &connection,
            &User {
                id: "7cb11ca6-6742-4eca-b49f-fb4275b158fc".to_string(),
                balance_sol: 1000000000000000000, // 1 SOL
                balance_usdc: 1000000000,         // 1 K USDC
            },
        )?;
    }

    // Create channels

    // MPMC channel shared across all the components
    let (circuit_breaker_sender, _) = broadcast::channel::<CircuitBreakerEvent>(1);

    // MPSC channel for order tx listening and handling
    let (cex_order_sender, cex_order_receiver) = mpsc::channel::<CexOrderEvent>(10);

    // components

    tasks.spawn(
        Server::run(
            config,
            cex_order_sender,
            circuit_breaker_sender.clone(),
            circuit_breaker_sender.subscribe(),
        )
        .map_err(SimpleCexError::from),
    );

    tasks.spawn(
        CexOrderHandler::run(
            cex_order_receiver,
            circuit_breaker_sender.clone(),
            circuit_breaker_sender.subscribe(),
        )
        .map_err(SimpleCexError::from),
    );

    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), SimpleCexError> {
    let config = Config::parse();
    let _guard = telemetry::init();

    info!("CEX is booting...");

    let mut tasks = JoinSet::new();

    run(&mut tasks, config.clone()).await?;

    // wait for all tasks to finish and reboot
    let mut delay = DEFAULT_BACKOFF_DURATION;
    let mut tick = Instant::now();

    // main loop, runs forever unless something goes horribly wrong
    while let Some(result) = tasks.join_next().await {
        match result? {
            Ok(result) => {
                warn!(
                    "One of the core components exited gracefully due to : {result:?}, remaining: {}",
                    &tasks.len()
                );

                // all tasks have exited gracefully
                if tasks.is_empty() {
                    let tock = tick.elapsed();
                    info!("Relayer exited after {tock:?}. ");

                    // enough time has passed since the last reboot to reset the backoff to it's default
                    if tock >= MINIMUM_TASK_LENGHT {
                        delay = DEFAULT_BACKOFF_DURATION;
                    } else {
                        // frequent reboots - start increasing backoff time by 10% with each try
                        delay = min(MAX_BACKOFF_DURATION, delay + delay / 10);
                    }
                    info!("Waiting {delay:?} before rebooting.");

                    // wait and try to fill the task queue
                    sleep(delay).await;
                    // match run(&mut tasks).await {
                    //     Ok(_) => {
                    //         warn!("Reboot attempt succesfull");
                    //     }
                    //     Err(why) => {
                    //         warn!("Reboot attempt failure {why:?}");
                    //     }
                    // };
                    run(&mut tasks, config.clone()).await?;
                    tick = Instant::now();
                }
            }

            // something went horribly wrong
            Err(why) => {
                error!(
                    message = "One of the core components exited with an error. This is fatal",
                    ?why
                );
                std::process::exit(1);
            }
        }
    }

    error!("Should have never gotten here!");
    drop(_guard);
    std::process::exit(1);
}
