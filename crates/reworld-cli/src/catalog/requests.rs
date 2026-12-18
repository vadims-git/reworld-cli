use super::{Client, Output, Result, escape, field, invalid, io_error, json, parse};
use serde_json::Value;

#[derive(clap::Subcommand)]
pub enum GameAction {
    /// List pending game requests by vote count.
    Requests {
        query: Option<String>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Request a game for review and add your vote. Requires rw auth login.
    Request {
        /// Steam App ID or HTTPS Steam store game link.
        #[arg(long)]
        steam: String,
    },
    /// Vote for a pending Steam App ID or remove your vote.
    Vote {
        steam: String,
        #[arg(long)]
        remove: bool,
    },
}

fn line(game: &Value) -> Result<String> {
    let votes = game["votes"].as_u64().ok_or_else(invalid)?;
    let mine = game["voted"].as_bool().ok_or_else(invalid)?;
    Ok(format!(
        "{}  {}  {votes} vote{}{}",
        escape(field(game, "steam")?),
        escape(field(game, "name")?),
        if votes == 1 { "" } else { "s" },
        if mine { "  (voted)" } else { "" }
    ))
}
impl Client {
    pub fn game_requests(&self, query: Option<&str>, offset: u32) -> Result<Output> {
        let url = self.endpoint(
            "/api/game-requests",
            &[
                ("q", query.unwrap_or_default()),
                ("offset", &offset.to_string()),
            ],
        )?;
        let mut req = self.agent.get(url);
        if self.creds.try_exists()? {
            req = req.header("Authorization", self.token()?);
        }
        let data = parse(req.call().map_err(io_error)?)?;
        let total = data["total"].as_u64().ok_or_else(invalid)?;
        let mut lines = vec![format!(
            "{total} pending game request{}",
            if total == 1 { "" } else { "s" }
        )];
        for row in data["items"].as_array().ok_or_else(invalid)? {
            lines.push(line(row)?);
        }
        if let Some(next) = data["next"].as_u64() {
            lines.push(format!("More requests available with --offset {next}"));
        }
        Ok(Output {
            data,
            human: lines.join("\n"),
        })
    }

    pub fn request_game(&self, steam: &str) -> Result<Output> {
        self.request_write("/api/game-requests", json!({"steam":steam}))
    }

    pub fn vote_game(&self, steam: &str, voted: bool) -> Result<Output> {
        self.request_write(
            "/api/game-requests/vote",
            json!({"steam":steam,"voted":voted}),
        )
    }

    fn request_write(&self, path: &str, payload: Value) -> Result<Output> {
        let data = parse(
            self.agent
                .post(format!("{}{path}", self.origin))
                .header("Authorization", self.token()?)
                .send_json(payload)
                .map_err(io_error)?,
        )?;
        let human = format!(
            "{}\n{}",
            line(&data)?,
            if data["voted"] == true {
                "Your vote is recorded. Reworld reviews new games before listing them."
            } else {
                "You have no vote on this request."
            }
        );
        Ok(Output { data, human })
    }
}
