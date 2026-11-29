/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The single-use tokens that open a terminal (`specs/005-terminal-pty`,
//! research R5, contracts/channels.md), as the Electron build's
//! `shell-request-authenticator.ts` mints them, tied to the view they are
//! handed to.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use base64::Engine;

use crate::messaging::View;

/// How many random bytes a token has, as the Electron build mints them.
const TOKEN_BYTES: usize = 128;
/// How long a token waits to be spent.
const TOKEN_LIFE: Duration = Duration::from_secs(5 * 60);
/// How many tokens wait at most.
const TOKEN_LIMIT: usize = 256;

struct Minted {
    value: Vec<u8>,
    view: View,
    minted_at: Instant,
}

/// The tokens not spent yet, one per scope and tab.
#[derive(Default)]
pub struct Tokens {
    minted: HashMap<(String, String), Minted>,
}

impl Tokens {
    /// A fresh token for the terminal `id` of `scope`, handed to `view`; it
    /// replaces an earlier one of the same scope and tab.
    pub fn mint(&mut self, scope: &str, id: &str, view: &View) -> String {
        self.mint_at(scope, id, view, Instant::now())
    }

    fn mint_at(&mut self, scope: &str, id: &str, view: &View, now: Instant) -> String {
        self.drop_expired(now);
        let mut value = vec![0u8; TOKEN_BYTES];
        getrandom::fill(&mut value).expect("the system's random source");
        let encoded = base64::engine::general_purpose::STANDARD.encode(&value);
        self.minted.insert(
            (scope.to_string(), id.to_string()),
            Minted {
                value,
                view: view.clone(),
                minted_at: now,
            },
        );
        while self.minted.len() > TOKEN_LIMIT {
            let oldest = self
                .minted
                .iter()
                .min_by_key(|(_, minted)| minted.minted_at)
                .map(|(key, _)| key.clone())
                .expect("more tokens than the limit");
            self.minted.remove(&oldest);
        }
        encoded
    }

    /// Whether `token` opens the terminal `id` of `scope` from `view`. The
    /// token of that scope and tab is spent by the check, whatever its result.
    pub fn check(&mut self, scope: &str, id: &str, view: &View, token: &str) -> bool {
        self.check_at(scope, id, view, token, Instant::now())
    }

    fn check_at(&mut self, scope: &str, id: &str, view: &View, token: &str, now: Instant) -> bool {
        self.drop_expired(now);
        let Some(minted) = self.minted.remove(&(scope.to_string(), id.to_string())) else {
            return false;
        };
        let Ok(given) = base64::engine::general_purpose::STANDARD.decode(token) else {
            return false;
        };
        minted.view == *view && same(&minted.value, &given)
    }

    fn drop_expired(&mut self, now: Instant) {
        self.minted
            .retain(|_, minted| now.duration_since(minted.minted_at) < TOKEN_LIFE);
    }
}

/// Compares in constant time for equal lengths, as `crypto.timingSafeEqual`.
fn same(expected: &[u8], given: &[u8]) -> bool {
    expected.len() == given.len()
        && expected
            .iter()
            .zip(given)
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCOPE: &str = "c1";
    const MAIN: View = View::Main;

    fn frame(id: &str) -> View {
        View::Cluster(id.into())
    }

    #[test]
    fn a_token_is_128_random_bytes_in_base64() {
        let mut tokens = Tokens::default();
        let one = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        let two = tokens.mint(SCOPE, "other", &frame(SCOPE));
        assert_eq!(one.len(), 172);
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&one)
            .unwrap();
        assert_eq!(decoded.len(), 128);
        assert_ne!(one, two);
    }

    // pc/main/freelens-proxy/proxy-functions/shell-request-authenticator/shell-request-authenticator.test.ts

    #[test]
    fn a_token_opens_its_terminal_once() {
        let mut tokens = Tokens::default();
        let token = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        assert!(tokens.check(SCOPE, "tab", &frame(SCOPE), &token));
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), &token));
    }

    #[test]
    fn a_token_of_another_tab_scope_or_view_is_refused() {
        let mut tokens = Tokens::default();
        let token = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        assert!(!tokens.check(SCOPE, "other", &frame(SCOPE), &token));
        assert!(!tokens.check("c2", "tab", &frame("c2"), &token));
        assert!(!tokens.check(SCOPE, "tab", &MAIN, &token));
        // The failed check from the main window spent it.
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), &token));
    }

    #[test]
    fn a_mismatched_check_spends_the_token() {
        let mut tokens = Tokens::default();
        let token = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        let wrong = tokens.mint("@standalone", "x", &MAIN);
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), &wrong));
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), &token));
    }

    #[test]
    fn empty_unknown_and_malformed_tokens_are_refused() {
        let mut tokens = Tokens::default();
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), ""));
        let token = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), "not base64!"));
        let token_again = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), &token[..100]));
        let short = base64::engine::general_purpose::STANDARD.encode([0u8; 16]);
        tokens.mint(SCOPE, "tab", &frame(SCOPE));
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), &short));
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), &token_again));
    }

    #[test]
    fn minting_again_replaces_the_earlier_token() {
        let mut tokens = Tokens::default();
        let first = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        let second = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        assert!(!tokens.check(SCOPE, "tab", &frame(SCOPE), &first));
        let third = tokens.mint(SCOPE, "tab", &frame(SCOPE));
        assert!(tokens.check(SCOPE, "tab", &frame(SCOPE), &third));
        assert_ne!(second, third);
    }

    #[test]
    fn a_token_expires_after_five_minutes() {
        let mut tokens = Tokens::default();
        let start = Instant::now();
        let token = tokens.mint_at(SCOPE, "tab", &frame(SCOPE), start);
        assert!(!tokens.check_at(
            SCOPE,
            "tab",
            &frame(SCOPE),
            &token,
            start + Duration::from_secs(5 * 60)
        ));
        let token = tokens.mint_at(SCOPE, "tab", &frame(SCOPE), start);
        assert!(tokens.check_at(
            SCOPE,
            "tab",
            &frame(SCOPE),
            &token,
            start + Duration::from_secs(5 * 60 - 1)
        ));
    }

    #[test]
    fn past_the_limit_the_oldest_token_is_dropped() {
        let mut tokens = Tokens::default();
        let start = Instant::now();
        let oldest = tokens.mint_at(SCOPE, "tab-0", &frame(SCOPE), start);
        for n in 1..=TOKEN_LIMIT {
            tokens.mint_at(
                SCOPE,
                &format!("tab-{n}"),
                &frame(SCOPE),
                start + Duration::from_millis(n as u64),
            );
        }
        assert_eq!(tokens.minted.len(), TOKEN_LIMIT);
        assert!(!tokens.check(SCOPE, "tab-0", &frame(SCOPE), &oldest));
    }
}
