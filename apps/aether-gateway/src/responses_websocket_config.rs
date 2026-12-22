//! Operator-tunable lifecycle limits for public Responses WebSocket sessions.
//!
//! A Responses WebSocket is reused by agent clients for many turns, with long
//! pauses between them while tools or sub-agents run. These limits decide how
//! long such a socket may live, how long it may sit idle between turns, and
//! how the gateway checks that both peers are still there. Every value is a
//! whole number of seconds; for the optional limits, zero disables them.

use std::time::Duration;

/// Default absolute connection lifetime, matching the provider's own
/// documented 60 minute WebSocket limit.
pub const DEFAULT_RESPONSES_WEBSOCKET_MAX_CONNECTION_SECS: u64 = 60 * 60;
/// The inter-turn idle limit is off by default: clients that do not reconnect
/// on their own would otherwise fail their next turn after a long pause.
pub const DEFAULT_RESPONSES_WEBSOCKET_IDLE_TIMEOUT_SECS: u64 = 0;
/// Default soft limit for one physical upstream connection. It leaves a margin
/// before the provider's 60 minute limit so a turn drains on our side instead
/// of being cut by the provider mid-output.
pub const DEFAULT_RESPONSES_WEBSOCKET_UPSTREAM_MAX_AGE_SECS: u64 = 55 * 60;
/// Default upstream keepalive Ping interval between turns.
pub const DEFAULT_RESPONSES_WEBSOCKET_UPSTREAM_PING_INTERVAL_SECS: u64 = 30;
/// Default time the upstream has to send any frame after a keepalive Ping.
pub const DEFAULT_RESPONSES_WEBSOCKET_UPSTREAM_PONG_TIMEOUT_SECS: u64 = 30;
/// Default client keepalive Ping interval.
pub const DEFAULT_RESPONSES_WEBSOCKET_CLIENT_PING_INTERVAL_SECS: u64 = 30;
/// By default an unanswered client keepalive is only logged. Some clients
/// read their socket only while a turn runs, so they answer a Ping between
/// turns only once they send the next request; closing them for that would
/// cut healthy sessions.
pub const DEFAULT_RESPONSES_WEBSOCKET_CLIENT_PONG_TIMEOUT_SECS: u64 = 0;

/// The shortest accepted absolute connection lifetime.
const MIN_MAX_CONNECTION_SECS: u64 = 60;
/// Keepalive and pong timers shorter than this would mostly measure jitter.
const MIN_KEEPALIVE_SECS: u64 = 5;

/// Lifecycle limits for public Responses WebSocket sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResponsesWebSocketLifecycleConfig {
    max_connection_duration: Duration,
    idle_timeout: Option<Duration>,
    upstream_max_age: Option<Duration>,
    upstream_ping_interval: Option<Duration>,
    upstream_pong_timeout: Duration,
    client_ping_interval: Option<Duration>,
    client_pong_timeout: Option<Duration>,
}

impl Default for ResponsesWebSocketLifecycleConfig {
    fn default() -> Self {
        Self::from_secs(ResponsesWebSocketLifecycleSecs::default())
    }
}

/// The raw, whole-second settings accepted from the command line or the
/// environment. Out-of-range values are clamped by
/// [`ResponsesWebSocketLifecycleConfig::from_secs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResponsesWebSocketLifecycleSecs {
    pub max_connection_secs: u64,
    pub idle_timeout_secs: u64,
    pub upstream_max_age_secs: u64,
    pub upstream_ping_interval_secs: u64,
    pub upstream_pong_timeout_secs: u64,
    pub client_ping_interval_secs: u64,
    pub client_pong_timeout_secs: u64,
}

impl Default for ResponsesWebSocketLifecycleSecs {
    fn default() -> Self {
        Self {
            max_connection_secs: DEFAULT_RESPONSES_WEBSOCKET_MAX_CONNECTION_SECS,
            idle_timeout_secs: DEFAULT_RESPONSES_WEBSOCKET_IDLE_TIMEOUT_SECS,
            upstream_max_age_secs: DEFAULT_RESPONSES_WEBSOCKET_UPSTREAM_MAX_AGE_SECS,
            upstream_ping_interval_secs: DEFAULT_RESPONSES_WEBSOCKET_UPSTREAM_PING_INTERVAL_SECS,
            upstream_pong_timeout_secs: DEFAULT_RESPONSES_WEBSOCKET_UPSTREAM_PONG_TIMEOUT_SECS,
            client_ping_interval_secs: DEFAULT_RESPONSES_WEBSOCKET_CLIENT_PING_INTERVAL_SECS,
            client_pong_timeout_secs: DEFAULT_RESPONSES_WEBSOCKET_CLIENT_PONG_TIMEOUT_SECS,
        }
    }
}

fn optional_secs(secs: u64, min: u64) -> Option<Duration> {
    (secs > 0).then(|| Duration::from_secs(secs.max(min)))
}

impl ResponsesWebSocketLifecycleConfig {
    /// Builds the runtime limits. The connection lifetime is at least one
    /// minute; zero disables the idle limit, the upstream age limit, either
    /// keepalive and the client pong timeout; keepalive intervals and pong
    /// timeouts are at least 5 seconds.
    pub fn from_secs(secs: ResponsesWebSocketLifecycleSecs) -> Self {
        Self {
            max_connection_duration: Duration::from_secs(
                secs.max_connection_secs.max(MIN_MAX_CONNECTION_SECS),
            ),
            idle_timeout: optional_secs(secs.idle_timeout_secs, 1),
            upstream_max_age: optional_secs(secs.upstream_max_age_secs, MIN_MAX_CONNECTION_SECS),
            upstream_ping_interval: optional_secs(
                secs.upstream_ping_interval_secs,
                MIN_KEEPALIVE_SECS,
            ),
            upstream_pong_timeout: Duration::from_secs(
                secs.upstream_pong_timeout_secs.max(MIN_KEEPALIVE_SECS),
            ),
            client_ping_interval: optional_secs(secs.client_ping_interval_secs, MIN_KEEPALIVE_SECS),
            client_pong_timeout: optional_secs(secs.client_pong_timeout_secs, MIN_KEEPALIVE_SECS),
        }
    }

    /// Absolute lifetime of one client socket, counted from its Upgrade.
    pub fn max_connection_duration(&self) -> Duration {
        self.max_connection_duration
    }

    /// Longest pause between one turn's terminal event and the next
    /// `response.create`; `None` disables the limit.
    pub fn idle_timeout(&self) -> Option<Duration> {
        self.idle_timeout
    }

    /// Soft lifetime of one physical upstream socket, counted from its
    /// handshake; `None` disables the limit.
    pub fn upstream_max_age(&self) -> Option<Duration> {
        self.upstream_max_age
    }

    /// Interval of keepalive Pings sent upstream between turns.
    pub fn upstream_ping_interval(&self) -> Option<Duration> {
        self.upstream_ping_interval
    }

    /// Time the upstream has to send any frame after a keepalive Ping.
    pub fn upstream_pong_timeout(&self) -> Duration {
        self.upstream_pong_timeout
    }

    /// Interval of keepalive Pings sent to the client.
    pub fn client_ping_interval(&self) -> Option<Duration> {
        self.client_ping_interval
    }

    /// Time the client has to send any frame after a keepalive Ping before
    /// it is closed; `None` only logs an unanswered Ping.
    pub fn client_pong_timeout(&self) -> Option<Duration> {
        self.client_pong_timeout
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_keep_the_provider_aligned_lifetime() {
        let config = ResponsesWebSocketLifecycleConfig::default();
        assert_eq!(config.max_connection_duration(), Duration::from_secs(3600));
        assert_eq!(config.idle_timeout(), None);
        assert_eq!(config.upstream_max_age(), Some(Duration::from_secs(3300)));
        assert_eq!(
            config.upstream_ping_interval(),
            Some(Duration::from_secs(30))
        );
        assert_eq!(config.upstream_pong_timeout(), Duration::from_secs(30));
        assert_eq!(config.client_ping_interval(), Some(Duration::from_secs(30)));
        assert_eq!(config.client_pong_timeout(), None);
    }

    #[test]
    fn zero_disables_optional_limits_and_small_values_are_clamped() {
        let config =
            ResponsesWebSocketLifecycleConfig::from_secs(ResponsesWebSocketLifecycleSecs {
                max_connection_secs: 1,
                idle_timeout_secs: 0,
                upstream_max_age_secs: 0,
                upstream_ping_interval_secs: 0,
                upstream_pong_timeout_secs: 0,
                client_ping_interval_secs: 1,
                client_pong_timeout_secs: 1,
            });
        assert_eq!(config.max_connection_duration(), Duration::from_secs(60));
        assert_eq!(config.idle_timeout(), None);
        assert_eq!(config.upstream_max_age(), None);
        assert_eq!(config.upstream_ping_interval(), None);
        assert_eq!(config.upstream_pong_timeout(), Duration::from_secs(5));
        assert_eq!(config.client_ping_interval(), Some(Duration::from_secs(5)));
        assert_eq!(config.client_pong_timeout(), Some(Duration::from_secs(5)));
    }
}
