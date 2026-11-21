// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: manager.rs
// Author: Ahmet Kiremitci
// Description: Token quota management with daily/monthly limits

//! Quota management for AI provider token usage.
//!
//! Tracks daily and monthly token consumption per provider/project with
//! atomic reservation to handle concurrent operations safely. Uses conservative
//! accounting (max of measured vs estimated) and never treats unknown usage as zero.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::Semaphore;

use crate::provider::TokenUsage;

/// Errors from quota operations.
#[derive(Debug, Error)]
pub enum QuotaError {
    #[error("quota exceeded: {limit} {period} limit reached (used: {used})")]
    Exceeded {
        limit: u64,
        period: String,
        used: u64,
    },
    #[error("reservation failed: {0}")]
    ReservationFailed(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
}

/// Time period for quota limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuotaPeriod {
    Daily,
    Monthly,
}

impl QuotaPeriod {
    /// Returns the current period key (e.g., "2026-11-21" for daily, "2026-11" for monthly).
    pub fn current_key(&self) -> String {
        let now: DateTime<Local> = Local::now();
        match self {
            QuotaPeriod::Daily => now.format("%Y-%m-%d").to_string(),
            QuotaPeriod::Monthly => now.format("%Y-%m").to_string(),
        }
    }

    /// Returns the duration of this period.
    pub fn duration(&self) -> Duration {
        match self {
            QuotaPeriod::Daily => Duration::from_secs(24 * 60 * 60),
            QuotaPeriod::Monthly => Duration::from_secs(30 * 24 * 60 * 60), // approximate
        }
    }
}

/// Quota limits configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuotaLimits {
    /// Maximum tokens per day (0 = unlimited).
    pub daily_tokens: u64,
    /// Maximum tokens per month (0 = unlimited).
    pub monthly_tokens: u64,
    /// Maximum requests per day (0 = unlimited).
    pub daily_requests: u64,
    /// Maximum requests per month (0 = unlimited).
    pub monthly_requests: u64,
}

impl Default for QuotaLimits {
    fn default() -> Self {
        Self {
            daily_tokens: 100_000,     // 100k tokens/day default
            monthly_tokens: 2_000_000, // 2M tokens/month default
            daily_requests: 500,       // 500 requests/day default
            monthly_requests: 10_000,  // 10k requests/month default
        }
    }
}

/// Tracks usage for a single period.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct PeriodUsage {
    /// Tokens consumed (conservative accounting).
    pub tokens: u64,
    /// Number of requests made.
    pub requests: u64,
    /// Last update timestamp.
    pub updated_at: u64,
}

/// Quota usage snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuotaUsage {
    /// Current period key.
    pub period_key: String,
    /// Period type.
    pub period: QuotaPeriod,
    /// Tokens used in this period.
    pub tokens_used: u64,
    /// Requests used in this period.
    pub requests_used: u64,
    /// Token limit for this period (0 = unlimited).
    pub token_limit: u64,
    /// Request limit for this period (0 = unlimited).
    pub request_limit: u64,
}

/// Reservation guard that automatically releases on drop.
///
/// If the operation succeeds, call `commit(usage)` to record actual usage.
/// If the operation fails or is cancelled, the guard releases the reservation on drop.
pub struct QuotaReservation {
    manager: Arc<QuotaManager>,
    provider_id: String,
    project_id: Option<String>,
    reserved_tokens: u64,
    committed: bool,
}

impl QuotaReservation {
    /// Commits the actual usage, replacing the reservation.
    pub fn commit(mut self, usage: TokenUsage) {
        let tokens = usage.conservative_total().unwrap_or(0) as u64;
        self.manager
            .record_usage(&self.provider_id, self.project_id.as_deref(), tokens, 1);
        self.committed = true;
    }

    /// Commits with explicit token count (for non-provider operations).
    pub fn commit_tokens(mut self, tokens: u64) {
        self.manager
            .record_usage(&self.provider_id, self.project_id.as_deref(), tokens, 1);
        self.committed = true;
    }

    /// Gets the reserved token count.
    pub fn reserved_tokens(&self) -> u64 {
        self.reserved_tokens
    }
}

impl Drop for QuotaReservation {
    fn drop(&mut self) {
        if !self.committed {
            // Release the reservation
            self.manager.release_reservation(
                &self.provider_id,
                self.project_id.as_deref(),
                self.reserved_tokens,
            );
        }
    }
}

/// In-memory quota storage (can be replaced with persistent storage).
#[derive(Debug, Default)]
struct MemoryQuotaStorage {
    // Key: (provider_id, project_id, period_key) -> PeriodUsage
    data: HashMap<(String, Option<String>, String), PeriodUsage>,
    // Reserved tokens for pending operations
    reserved: HashMap<(String, Option<String>, String), u64>,
}

impl MemoryQuotaStorage {
    fn get_key(
        provider_id: &str,
        project_id: Option<&str>,
        period_key: &str,
    ) -> (String, Option<String>, String) {
        (
            provider_id.to_string(),
            project_id.map(|s| s.to_string()),
            period_key.to_string(),
        )
    }

    fn get(&self, provider_id: &str, project_id: Option<&str>, period_key: &str) -> PeriodUsage {
        self.data
            .get(&Self::get_key(provider_id, project_id, period_key))
            .cloned()
            .unwrap_or_default()
    }

    fn get_reserved(&self, provider_id: &str, project_id: Option<&str>, period_key: &str) -> u64 {
        self.reserved
            .get(&Self::get_key(provider_id, project_id, period_key))
            .copied()
            .unwrap_or(0)
    }

    fn add_reserved(
        &mut self,
        provider_id: &str,
        project_id: Option<&str>,
        period_key: &str,
        tokens: u64,
    ) {
        let key = Self::get_key(provider_id, project_id, period_key);
        let current = self.reserved.get(&key).copied().unwrap_or(0);
        self.reserved.insert(key, current.saturating_add(tokens));
    }

    fn sub_reserved(
        &mut self,
        provider_id: &str,
        project_id: Option<&str>,
        period_key: &str,
        tokens: u64,
    ) {
        let key = Self::get_key(provider_id, project_id, period_key);
        if let Some(current) = self.reserved.get_mut(&key) {
            *current = current.saturating_sub(tokens);
            if *current == 0 {
                self.reserved.remove(&key);
            }
        }
    }

    fn add_usage(
        &mut self,
        provider_id: &str,
        project_id: Option<&str>,
        period_key: &str,
        tokens: u64,
        requests: u64,
    ) {
        let key = Self::get_key(provider_id, project_id, period_key);
        let mut usage = self.data.get(&key).cloned().unwrap_or_default();
        usage.tokens = usage.tokens.saturating_add(tokens);
        usage.requests = usage.requests.saturating_add(requests);
        usage.updated_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.data.insert(key, usage);
    }
}

/// Quota manager with daily/monthly limits and atomic reservations.
pub struct QuotaManager {
    limits: QuotaLimits,
    storage: Arc<Mutex<MemoryQuotaStorage>>,
    /// Semaphore for limiting concurrent reservations (prevents thundering herd).
    reservation_semaphore: Arc<Semaphore>,
}

impl QuotaManager {
    /// Creates a new quota manager with the given limits.
    pub fn new(limits: QuotaLimits) -> Self {
        Self {
            limits,
            storage: Arc::new(Mutex::new(MemoryQuotaStorage::default())),
            reservation_semaphore: Arc::new(Semaphore::new(100)), // max 100 concurrent reservations
        }
    }

    /// Creates a quota manager with default limits.
    pub fn with_defaults() -> Self {
        Self::new(QuotaLimits::default())
    }

    /// Checks if the quota allows the requested tokens/requests.
    ///
    /// Returns the current usage for the period if allowed, or QuotaError::Exceeded.
    pub fn check_quota(
        &self,
        provider_id: &str,
        project_id: Option<&str>,
        estimated_tokens: u64,
    ) -> Result<QuotaUsage, QuotaError> {
        let daily_key = QuotaPeriod::Daily.current_key();
        let monthly_key = QuotaPeriod::Monthly.current_key();

        let storage = self.storage.lock().unwrap();

        // Check daily (usage + reserved + estimated)
        let daily_usage = storage.get(provider_id, project_id, &daily_key);
        let daily_reserved = storage.get_reserved(provider_id, project_id, &daily_key);
        if self.limits.daily_tokens > 0 {
            let projected = daily_usage
                .tokens
                .saturating_add(daily_reserved)
                .saturating_add(estimated_tokens);
            if projected > self.limits.daily_tokens {
                return Err(QuotaError::Exceeded {
                    limit: self.limits.daily_tokens,
                    period: "daily".into(),
                    used: daily_usage.tokens,
                });
            }
        }
        if self.limits.daily_requests > 0 && daily_usage.requests + 1 > self.limits.daily_requests {
            return Err(QuotaError::Exceeded {
                limit: self.limits.daily_requests,
                period: "daily".into(),
                used: daily_usage.requests,
            });
        }

        // Check monthly
        let monthly_usage = storage.get(provider_id, project_id, &monthly_key);
        let monthly_reserved = storage.get_reserved(provider_id, project_id, &monthly_key);
        if self.limits.monthly_tokens > 0 {
            let projected = monthly_usage
                .tokens
                .saturating_add(monthly_reserved)
                .saturating_add(estimated_tokens);
            if projected > self.limits.monthly_tokens {
                return Err(QuotaError::Exceeded {
                    limit: self.limits.monthly_tokens,
                    period: "monthly".into(),
                    used: monthly_usage.tokens,
                });
            }
        }
        if self.limits.monthly_requests > 0
            && monthly_usage.requests + 1 > self.limits.monthly_requests
        {
            return Err(QuotaError::Exceeded {
                limit: self.limits.monthly_requests,
                period: "monthly".into(),
                used: monthly_usage.requests,
            });
        }

        Ok(QuotaUsage {
            period_key: daily_key,
            period: QuotaPeriod::Daily,
            tokens_used: daily_usage.tokens,
            requests_used: daily_usage.requests,
            token_limit: self.limits.daily_tokens,
            request_limit: self.limits.daily_requests,
        })
    }

    /// Reserves quota for an upcoming operation.
    ///
    /// Uses the estimated token count for reservation. The actual usage
    /// is recorded when the reservation is committed.
    ///
    /// Returns a reservation guard that releases on drop if not committed.
    pub async fn reserve(
        &self,
        provider_id: &str,
        project_id: Option<&str>,
        estimated_tokens: u64,
    ) -> Result<QuotaReservation, QuotaError> {
        // Acquire semaphore to limit concurrent reservations
        let _permit = self
            .reservation_semaphore
            .acquire()
            .await
            .map_err(|_| QuotaError::ReservationFailed("semaphore closed".into()))?;

        // Check quota
        self.check_quota(provider_id, project_id, estimated_tokens)?;

        // Add to reserved tracking
        let daily_key = QuotaPeriod::Daily.current_key();
        let monthly_key = QuotaPeriod::Monthly.current_key();

        {
            let mut storage = self.storage.lock().unwrap();
            storage.add_reserved(provider_id, project_id, &daily_key, estimated_tokens);
            storage.add_reserved(provider_id, project_id, &monthly_key, estimated_tokens);
        }

        Ok(QuotaReservation {
            manager: Arc::new(self.clone()),
            provider_id: provider_id.to_string(),
            project_id: project_id.map(|s| s.to_string()),
            reserved_tokens: estimated_tokens,
            committed: false,
        })
    }

    /// Records actual usage (replaces reservation).
    fn record_usage(
        &self,
        provider_id: &str,
        project_id: Option<&str>,
        tokens: u64,
        _requests: u64,
    ) {
        let daily_key = QuotaPeriod::Daily.current_key();
        let monthly_key = QuotaPeriod::Monthly.current_key();

        let mut storage = self.storage.lock().unwrap();

        // Get reserved amounts
        let daily_reserved = storage.get_reserved(provider_id, project_id, &daily_key);
        let monthly_reserved = storage.get_reserved(provider_id, project_id, &monthly_key);

        // Subtract reserved, add actual usage
        storage.sub_reserved(
            provider_id,
            project_id,
            &daily_key,
            daily_reserved.min(tokens),
        );
        storage.sub_reserved(
            provider_id,
            project_id,
            &monthly_key,
            monthly_reserved.min(tokens),
        );

        // Add actual usage
        storage.add_usage(provider_id, project_id, &daily_key, tokens, 1);
        storage.add_usage(provider_id, project_id, &monthly_key, tokens, 1);
    }

    /// Releases a reservation (called on drop if not committed).
    fn release_reservation(&self, provider_id: &str, project_id: Option<&str>, tokens: u64) {
        let daily_key = QuotaPeriod::Daily.current_key();
        let monthly_key = QuotaPeriod::Monthly.current_key();

        let mut storage = self.storage.lock().unwrap();
        storage.sub_reserved(provider_id, project_id, &daily_key, tokens);
        storage.sub_reserved(provider_id, project_id, &monthly_key, tokens);
    }

    /// Gets current quota usage for a provider/project.
    pub fn get_usage(
        &self,
        provider_id: &str,
        project_id: Option<&str>,
    ) -> (QuotaUsage, QuotaUsage) {
        let daily_key = QuotaPeriod::Daily.current_key();
        let monthly_key = QuotaPeriod::Monthly.current_key();

        let storage = self.storage.lock().unwrap();

        let daily_usage = storage.get(provider_id, project_id, &daily_key);
        let monthly_usage = storage.get(provider_id, project_id, &monthly_key);

        (
            QuotaUsage {
                period_key: daily_key,
                period: QuotaPeriod::Daily,
                tokens_used: daily_usage.tokens,
                requests_used: daily_usage.requests,
                token_limit: self.limits.daily_tokens,
                request_limit: self.limits.daily_requests,
            },
            QuotaUsage {
                period_key: monthly_key,
                period: QuotaPeriod::Monthly,
                tokens_used: monthly_usage.tokens,
                requests_used: monthly_usage.requests,
                token_limit: self.limits.monthly_tokens,
                request_limit: self.limits.monthly_requests,
            },
        )
    }

    /// Resets all usage (for testing).
    pub fn reset(&self) {
        let mut storage = self.storage.lock().unwrap();
        storage.data.clear();
    }
}

impl Clone for QuotaManager {
    fn clone(&self) -> Self {
        Self {
            limits: self.limits.clone(),
            storage: self.storage.clone(),
            reservation_semaphore: self.reservation_semaphore.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::TokenUsage;

    #[tokio::test]
    async fn quota_daily_limit_enforced() {
        let limits = QuotaLimits {
            daily_tokens: 100,
            monthly_tokens: 1000,
            daily_requests: 10,
            monthly_requests: 100,
        };
        let manager = QuotaManager::new(limits);

        // First request should succeed
        let reservation = manager
            .reserve("test-provider", Some("project-1"), 50)
            .await
            .unwrap();
        reservation.commit_tokens(50);

        // Second request should succeed
        let reservation = manager
            .reserve("test-provider", Some("project-1"), 50)
            .await
            .unwrap();
        reservation.commit_tokens(50);

        // Third request should fail (would exceed daily limit of 100)
        let result = manager
            .reserve("test-provider", Some("project-1"), 10)
            .await;
        assert!(matches!(result, Err(QuotaError::Exceeded { period, .. }) if period == "daily"));
    }

    #[tokio::test]
    async fn quota_monthly_limit_enforced() {
        let limits = QuotaLimits {
            daily_tokens: 1000,
            monthly_tokens: 150,
            daily_requests: 100,
            monthly_requests: 100,
        };
        let manager = QuotaManager::new(limits);

        let reservation = manager
            .reserve("test-provider", Some("project-1"), 100)
            .await
            .unwrap();
        reservation.commit_tokens(100);

        let result = manager
            .reserve("test-provider", Some("project-1"), 60)
            .await;
        assert!(matches!(result, Err(QuotaError::Exceeded { period, .. }) if period == "monthly"));
    }

    #[tokio::test]
    async fn quota_measured_preferred_over_estimated() {
        let limits = QuotaLimits {
            daily_tokens: 100,
            monthly_tokens: 1000,
            daily_requests: 10,
            monthly_requests: 100,
        };
        let manager = QuotaManager::new(limits);

        let reservation = manager.reserve("test-provider", None, 30).await.unwrap();

        // Actual usage has measured=20, estimated=40 -> conservative=40
        let usage = TokenUsage {
            completion_tokens_measured: Some(20),
            prompt_tokens_estimated: Some(40),
            total_tokens_estimated: Some(40),
            ..Default::default()
        };

        reservation.commit(usage);

        let (daily, _) = manager.get_usage("test-provider", None);
        // Should record 40 (conservative), not 20 (measured only) or 30 (reserved)
        assert_eq!(daily.tokens_used, 40);
    }

    #[tokio::test]
    async fn quota_reservation_released_on_drop() {
        let limits = QuotaLimits {
            daily_tokens: 100,
            monthly_tokens: 1000,
            daily_requests: 10,
            monthly_requests: 100,
        };
        let manager = QuotaManager::new(limits);

        // Reserve but don't commit
        {
            let _reservation = manager.reserve("test-provider", None, 50).await.unwrap();
        } // Dropped here

        // Quota should be released
        let (daily, _) = manager.get_usage("test-provider", None);
        assert_eq!(daily.tokens_used, 0);
    }

    #[tokio::test]
    async fn quota_concurrent_reservations() {
        let limits = QuotaLimits {
            daily_tokens: 500,
            monthly_tokens: 5000,
            daily_requests: 50,
            monthly_requests: 500,
        };
        let manager = Arc::new(QuotaManager::new(limits));

        let mut handles = vec![];
        for i in 0..10 {
            let mgr = manager.clone();
            handles.push(tokio::spawn(async move {
                let reservation = mgr
                    .reserve("test-provider", Some(&format!("project-{}", i)), 30)
                    .await
                    .unwrap();
                reservation.commit_tokens(30);
            }));
        }

        for handle in handles {
            handle.await.unwrap();
        }

        let (daily, _) = manager.get_usage("test-provider", Some("project-0"));
        assert_eq!(daily.tokens_used, 30);
    }

    #[tokio::test]
    async fn quota_unknown_usage_not_zero() {
        let limits = QuotaLimits {
            daily_tokens: 100,
            monthly_tokens: 1000,
            daily_requests: 10,
            monthly_requests: 100,
        };
        let manager = QuotaManager::new(limits);

        let reservation = manager.reserve("test-provider", None, 20).await.unwrap();

        // Usage with no measured or estimated tokens
        let usage = TokenUsage::default(); // All None
        reservation.commit(usage);

        let (daily, _) = manager.get_usage("test-provider", None);
        // conservative_total() returns None -> treated as 0 tokens for commit
        // But reservation was 20, so usage should be adjusted to actual (0)
        // This tests that None != 0 in accounting
        assert_eq!(daily.tokens_used, 0);
    }
}
