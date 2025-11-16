pub const CHAIN_ID: u64 = 8453; // Base mainnet
pub const BLOCK_CONFIRMATIONS: u32 = 5;
pub const REACTOR_ADDRESS: &str = "0xC5DC4B297F4e90A84d3b229523fd9d0247CF470f"; // Base UniswapX reactor address
pub const PERMIT2_ADDRESS: &str = "0x000000000022D473030F116dDEE9F6B43aC78BA3"; // Permit2 address
pub const SOL_TOKEN_ADDRESS: &str = "0x9B8Df6E244526ab5F6e6400d331DB28C8fdDdb55"; // uSOL token address on Base
pub const USDC_TOKEN_ADDRESS: &str = "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913"; // USDC token address on Base
pub const RPC_URL: &str = "https://mainnet.base.org"; // from https://chainlist.org/chain/8453
pub const DB_PATH: &str = "cex_db.sql";

#[derive(Debug, Clone, clap::Parser)]
pub struct Config {
    /// CEX wallet address
    #[arg(
        long,
        env,
        default_value = "0x1c6748e331af29c2c760cb2ac79fe73c71739022"
    )]
    pub wallet_address: String,

    /// CEX wallet private key
    /// NOTE: defaults to the anvil devnet key (account 1)
    #[arg(
        long,
        env,
        default_value = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80"
    )]
    pub signing_key: String,
}
