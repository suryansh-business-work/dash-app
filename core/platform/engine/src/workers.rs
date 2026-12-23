//! Services of the platform that are not portals (`core/platform/workers`): no database, no web app, only RabbitMQ.
//! A worker hears the events it binds on a queue of its own, declared as a portal's is (durable, with a dead-letter
//! queue), takes them one at a time, and tells what it did with events named after itself (`<worker>.<what>.<did>`;
//! RabbitMQ lets it publish nothing else).
//!
//! ```ignore
//! struct Renderer;
//! impl Worker for Renderer {
//!     fn on_event<'a>(&'a self, ev: Envelope, out: &'a Publisher) -> BoxFuture<'a, Result<(), String>> {
//!         Box::pin(async move { out.send(&Envelope::new("reel-render.exports.updated", "reel-render", &ev.org_id, "", 1, json!({}))).await })
//!     }
//! }
//! workers::serve(&url, "reel-render", &["marketing.reel-exports.created".into()], &Renderer).await
//! ```

use crate::events::{Envelope, check_sender, declare, publish};
use crate::extension::BoxFuture;
use futures::StreamExt;
use lapin::options::{
    BasicAckOptions, BasicConsumeOptions, BasicNackOptions, BasicQosOptions, ConfirmSelectOptions,
};
use lapin::types::FieldTable;
use lapin::{Channel, Connection, ConnectionProperties};

/// What a worker does with an event it hears. An error sends the event to the worker's dead-letter queue.
pub trait Worker: Send + Sync {
    fn on_event<'a>(
        &'a self,
        ev: Envelope,
        out: &'a Publisher,
    ) -> BoxFuture<'a, Result<(), String>>;
}

/// Sends events right away, with a confirm from RabbitMQ: a worker keeps no outbox.
pub struct Publisher {
    channel: Channel,
}

impl Publisher {
    pub async fn send(&self, ev: &Envelope) -> Result<(), String> {
        let body = serde_json::to_vec(ev).map_err(|e| e.to_string())?;
        publish(&self.channel, &ev.kind, &ev.id, &body).await
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Opens a connection named after the worker, with a channel to publish on.
pub async fn connect(url: &str, name: &str) -> Result<(Connection, Publisher), String> {
    let props = ConnectionProperties::default().with_connection_name(name.into());
    let conn = Connection::connect(url, props).await.map_err(err)?;
    let channel = conn.create_channel().await.map_err(err)?;
    channel
        .confirm_select(ConfirmSelectOptions::default())
        .await
        .map_err(err)?;
    Ok((conn, Publisher { channel }))
}

/// Hears `keys` on the queue `name` and hands each event to `worker`, one at a time. An event that is not one, or
/// whose sender may not send it, never reaches the worker. Returns when the connection drops; call it again to go on.
pub async fn serve(
    url: &str,
    name: &str,
    keys: &[String],
    worker: &dyn Worker,
) -> Result<(), String> {
    let (conn, out) = connect(url, name).await?;
    let channel = conn.create_channel().await.map_err(err)?;
    declare(&channel, name, keys).await.map_err(err)?;
    channel
        .basic_qos(1, BasicQosOptions::default())
        .await
        .map_err(err)?;
    let mut deliveries = channel
        .basic_consume(
            name.into(),
            name.into(),
            BasicConsumeOptions::default(),
            FieldTable::default(),
        )
        .await
        .map_err(err)?;
    tracing::info!(queue = %name, "worker listening");
    while let Some(delivery) = deliveries.next().await {
        let delivery = delivery.map_err(err)?;
        let key = delivery.routing_key.as_str();
        let done = match serde_json::from_slice::<Envelope>(&delivery.data) {
            Ok(ev) => match check_sender(&ev, key) {
                Ok(()) => worker.on_event(ev, &out).await,
                Err(e) => Err(e),
            },
            Err(e) => Err(format!("bad event: {e}")),
        };
        match done {
            Ok(()) => delivery.acker.ack(BasicAckOptions::default()).await,
            Err(e) => {
                tracing::error!(error = %e, key = %key, "event failed; sent to the dead-letter queue");
                let nack = BasicNackOptions {
                    requeue: false,
                    ..Default::default()
                };
                delivery.acker.nack(nack).await
            }
        }
        .map_err(err)?;
    }
    Err("the consumer closed".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::Mutex;

    /// Keeps what it hears; answers the asks with `wtest.answers.created` and fails the ones asking for it.
    struct Echo {
        heard: Arc<Mutex<Vec<String>>>,
    }

    impl Worker for Echo {
        fn on_event<'a>(
            &'a self,
            ev: Envelope,
            out: &'a Publisher,
        ) -> BoxFuture<'a, Result<(), String>> {
            Box::pin(async move {
                self.heard.lock().await.push(ev.kind.clone());
                if ev.data["fail"] == true {
                    return Err("asked to fail".into());
                }
                if !ev.kind.starts_with("wsrc.") {
                    return Ok(());
                }
                let answer = Envelope::new(
                    "wtest.answers.created",
                    "wtest",
                    &ev.org_id,
                    "",
                    ev.hops + 1,
                    json!({ "to": ev.id }),
                );
                out.send(&answer).await
            })
        }
    }

    /// A real RabbitMQ round trip (`TEST_AMQP_URL`, set in CI).
    #[tokio::test]
    async fn a_worker_hears_its_events_and_answers_them() {
        let Ok(url) = std::env::var("TEST_AMQP_URL") else {
            eprintln!("TEST_AMQP_URL not set: skipping the worker round trip");
            return;
        };
        let asks = Arc::new(Mutex::new(Vec::new()));
        let answers = Arc::new(Mutex::new(Vec::new()));
        let worker = Echo {
            heard: asks.clone(),
        };
        let listener = Echo {
            heard: answers.clone(),
        };
        let u = url.clone();
        tokio::spawn(async move { serve(&u, "wtest", &["wsrc.asks.*".into()], &worker).await });
        let u = url.clone();
        tokio::spawn(async move {
            serve(&u, "wtest-listener", &["wtest.answers.*".into()], &listener).await
        });
        tokio::time::sleep(Duration::from_secs(2)).await;
        let (_conn, out) = connect(&url, "wtest-sender").await.unwrap();
        let ask = |data| Envelope::new("wsrc.asks.created", "wsrc", "acme", "", 0, data);
        out.send(&ask(json!({ "n": 1 }))).await.unwrap();
        out.send(&ask(json!({ "fail": true }))).await.unwrap();
        let forged = Envelope::new("wsrc.asks.created", "other", "acme", "", 0, json!({}));
        out.send(&forged).await.unwrap();
        publish(&out.channel, "wsrc.asks.created", "x", b"not json")
            .await
            .unwrap();
        for _ in 0..40 {
            if !answers.lock().await.is_empty() && asks.lock().await.len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_eq!(asks.lock().await.len(), 2);
        assert_eq!(*answers.lock().await, vec!["wtest.answers.created"]);
        assert!(
            connect("amqp://nobody:nothing@127.0.0.1:1/%2f", "x")
                .await
                .is_err()
        );
    }
}
