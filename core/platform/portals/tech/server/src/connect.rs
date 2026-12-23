//! Work through the organization's connections in Integrations: the channels of its Slack workspace and the records of
//! its DNS provider. Tech holds no key. A question goes out as `tech.connection-requests.created`; Integrations does it
//! with the connection of that kind and answers with `integrations.connection-answers.created`, whose `source` is
//! `tech.connection-requests:<id>`. The answer is kept for a day so the one waiting can read it.

use portal_engine::asks::Line;

/// How Tech asks Integrations.
pub const LINE: Line = Line {
    portal: "tech",
    table: "tech_connection_requests",
    fallback: "The connection could not do this.",
};
