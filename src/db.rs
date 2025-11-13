use std::path::PathBuf;

use rusqlite::{Connection, Result};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct User {
    pub id: String,
    // NOTE: this should likely be at least u128, or better yet stored as 256 bytes array
    pub balance_sol: u64,
    pub balance_usdc: u64,
}

pub fn init(path: &PathBuf) -> Result<Connection, rusqlite::Error> {
    Connection::open(path)
}

pub fn create_users_table(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute(
        "CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            balance_usdc INTEGER NOT NULL,
            balance_sol BIGINT NOT NULL
        )",
        (),
    )?;

    Ok(())
}

pub fn upsert_user(connection: &Connection, user: &User) -> Result<(), rusqlite::Error> {
    connection.execute(
        "REPLACE INTO users (id, balance_usdc, balance_sol) VALUES (?1, ?2, ?3)",
        (&user.id, user.balance_usdc, user.balance_sol),
    )?;

    Ok(())
}

pub fn query_user(connection: &Connection, user_id: String) -> Result<User, rusqlite::Error> {
    connection.query_row(
        "SELECT id, balance_sol, balance_usdc FROM users WHERE id = ?1",
        [user_id],
        |row| {
            Ok(User {
                id: row.get(0)?,
                balance_sol: row.get(1)?,
                balance_usdc: row.get(2)?,
            })
        },
    )
}
