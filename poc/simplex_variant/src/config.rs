use crate::payload::{Hash, hash};
use serde::Serialize;

pub const N: usize = 15;
pub const Q: u32 = 11;
pub const F: usize = 4;
pub const D: usize = 5;
pub const MS: u64 = 1_000_000;
pub const VIEW_CAP: u64 = 8;

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Full,
    Coded,
    OsFull,
    OsCoded,
    Auto,
}
impl Mode {
    pub fn optimized(self) -> bool {
        matches!(self, Self::OsFull | Self::OsCoded | Self::Auto)
    }
}

// Omit K=1 from the signing preimage for byte-compatible legacy domains.
fn legacy_lookahead(k: &u64) -> bool {
    *k == 1
}

#[derive(Clone, Debug, Serialize)]
pub struct Config {
    pub mode: Mode,
    pub topology: String,
    pub blocks: u64,
    pub bytes: usize,
    pub seed: u64,
    pub leader: usize,
    pub lease: u64,
    #[serde(skip_serializing_if = "legacy_lookahead")]
    pub lookahead: u64,
    pub window: u64,
    pub tail: u64,
    pub byte_limit: u64,
    pub grid_us: u64,
    pub pace_us: u64,
    pub exec_us: u64,
    pub mbps: u64,
    pub timeout_us: u64,
    pub adaptive: bool,
    pub ac_delay_us: u64,
    pub withhold_view: u64,
    pub cutoff_ms: u64,
    pub silent: usize,
    pub burst_bytes: usize,
    pub encode_us: u64,
    pub decode_us: u64,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::OsFull,
            topology: "r1".into(),
            blocks: 16,
            bytes: 4096,
            seed: 42,
            leader: 0,
            lease: 500,
            lookahead: 1,
            window: 2,
            tail: 0,
            byte_limit: 8_000_000,
            grid_us: 10000,
            pace_us: 10000,
            exec_us: 250,
            mbps: 1000,
            timeout_us: 500000,
            adaptive: false,
            ac_delay_us: 0,
            withhold_view: 0,
            cutoff_ms: 120000,
            silent: 0,
            burst_bytes: 0,
            encode_us: 0,
            decode_us: 0,
        }
    }
}
impl Config {
    pub const USAGE: &'static str = "simplex-variant --mode full|coded|os-full|os-coded|auto --topology r1|r2 [--blocks N --bytes N --seed N --leader 0..14 --lease N --lookahead 1|2 --window 0..8 --tail N --byte-limit N --adaptive --grid-us N --pace-us N --exec-us N --mbps N --timeout-us N --ac-delay-us N --withhold-view V --cutoff-ms N --silent 0..4 --burst-bytes N --encode-us N --decode-us N]";
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut cfg = Self::default();
        while let Some(key) = args.next() {
            if key == "--adaptive" {
                cfg.adaptive = true;
                continue;
            }
            let v = args
                .next()
                .ok_or_else(|| format!("expected value after {key}"))?;
            macro_rules! n {
                () => {
                    v.parse().map_err(|_| format!("invalid {key}"))?
                };
            }
            match key.as_str() {
                "--mode" => {
                    cfg.mode = match v.as_str() {
                        "full" => Mode::Full,
                        "coded" => Mode::Coded,
                        "os-full" => Mode::OsFull,
                        "os-coded" => Mode::OsCoded,
                        "auto" => Mode::Auto,
                        _ => return Err(format!("unknown mode {v}")),
                    }
                }
                "--topology" => cfg.topology = v,
                "--blocks" => cfg.blocks = n!(),
                "--bytes" => cfg.bytes = n!(),
                "--seed" => cfg.seed = n!(),
                "--leader" => cfg.leader = n!(),
                "--lease" => cfg.lease = n!(),
                "--lookahead" => cfg.lookahead = n!(),
                "--window" => cfg.window = n!(),
                "--tail" => cfg.tail = n!(),
                "--byte-limit" => cfg.byte_limit = n!(),
                "--grid-us" => cfg.grid_us = n!(),
                "--pace-us" => cfg.pace_us = n!(),
                "--exec-us" => cfg.exec_us = n!(),
                "--mbps" => cfg.mbps = n!(),
                "--timeout-us" => cfg.timeout_us = n!(),
                "--ac-delay-us" => cfg.ac_delay_us = n!(),
                "--withhold-view" => cfg.withhold_view = n!(),
                "--cutoff-ms" => cfg.cutoff_ms = n!(),
                "--silent" => cfg.silent = n!(),
                "--burst-bytes" => cfg.burst_bytes = n!(),
                "--encode-us" => cfg.encode_us = n!(),
                "--decode-us" => cfg.decode_us = n!(),
                _ => return Err(format!("unknown argument {key}")),
            }
        }
        if !matches!(cfg.topology.as_str(), "r1" | "r2")
            || cfg.blocks == 0
            || cfg.blocks > cfg.lease
            || cfg.lease > 10_000
            || cfg.tail >= cfg.lease
            || cfg.silent > F
            || cfg.leader >= N - cfg.silent
            || cfg.window > VIEW_CAP
            || cfg.bytes == 0
            || cfg.bytes.max(cfg.burst_bytes) > 2_000_000
            || cfg.byte_limit == 0
            || cfg.byte_limit > 1_000_000_000
            || !(1..=1_000_000).contains(&cfg.mbps)
            || !(1..=1200000).contains(&cfg.cutoff_ms)
            || !(1..=10000).contains(&cfg.grid_us)
            || cfg.timeout_us == 0
            || [
                cfg.timeout_us,
                cfg.ac_delay_us,
                cfg.pace_us,
                cfg.exec_us,
                cfg.encode_us,
                cfg.decode_us,
            ]
            .iter()
            .any(|t| *t > 120000000)
        {
            return Err("invalid range for single-lease committee".into());
        }
        if !(1..=2).contains(&cfg.lookahead) || (cfg.lookahead == 2 && !cfg.mode.optimized()) {
            return Err("lookahead must be 1, or 2 for OS-1".into());
        }
        if !cfg.mode.optimized() && (cfg.ac_delay_us != 0 || cfg.adaptive) {
            return Err("AC delay and adaptive windows require OS-1".into());
        }
        Ok(cfg)
    }
    pub fn cid(&self) -> Hash {
        hash(&serde_json::to_vec(self).unwrap())
    }
    pub fn size(&self, j: u64) -> usize {
        if self.burst_bytes > 0 && j > self.blocks / 3 && j <= 2 * self.blocks / 3 {
            self.burst_bytes
        } else {
            self.bytes
        }
    }
    pub fn release(&self, j: u64) -> u64 {
        (j - 1) * self.pace_us * 1000
    }
    pub fn split(&self) -> bool {
        self.topology == "r2"
    }
    pub fn active(&self) -> usize {
        N - self.silent
    }
    pub fn hard(&self, v: u64) -> u64 {
        if self.mode.optimized() {
            self.window
                .min((self.lease + 1 - v).saturating_sub(self.tail))
        } else {
            1
        }
    }
    pub fn coded(&self, j: u64) -> bool {
        match self.mode {
            Mode::Coded | Mode::OsCoded => true,
            Mode::Full | Mode::OsFull => false,
            Mode::Auto => {
                // 8 remote full copies vs 14/5 shard-equivalents. Allow one
                // relay hop, an ingress budget at link witnesses and codec work.
                let serial_us = self.size(j) as u64 * 8 / self.mbps;
                3 * serial_us
                    > (if self.split() { 8000 } else { 2000 }) + self.encode_us + self.decode_us
            }
        }
    }
    pub fn work(&self, j: u64) -> u64 {
        let bytes = self.size(j) as u64;
        if self.coded(j) {
            14 * (bytes.div_ceil(D as u64) + 256)
        } else {
            8 * bytes
        }
    }
}
