//! Local server: the same router as the Lambda, with the dev auth layer injected.
//! Env: PORT (3001), BIND_HOST (IPv4 address, default 127.0.0.1; 0.0.0.0 lets other machines reach the dev login bypass),
//! DYNAMODB_ENDPOINT (DynamoDB Local; unset = in-memory store), TABLE_NAME (adventure-sketch),
//! RESEARCH_MODE (`stub` default, or `bedrock`), FX_MODE (`live` fetches rates; default fixed stub rates), WEB_BASE_URL.
use adventure_sketch_domain::store::MemStore;
use adventure_sketch_lambda::{dynamo::DynamoStore, wiring::local_app};
use adventure_sketch_local::dev_router;
use std::sync::Arc;

#[tokio::main]
async fn main() {
    if std::env::var("RESEARCH_MODE").is_err() {
        std::env::set_var("RESEARCH_MODE", "stub");
    }
    let (store, ddb): (Arc<dyn adventure_sketch_domain::store::Store>, _) =
        match std::env::var("DYNAMODB_ENDPOINT")
            .ok()
            .filter(|e| !e.is_empty())
        {
            Some(endpoint) => {
                // DynamoDB Local accepts any credentials and region
                for (k, v) in [
                    ("AWS_ACCESS_KEY_ID", "local"),
                    ("AWS_SECRET_ACCESS_KEY", "local"),
                    ("AWS_REGION", "us-east-2"),
                ] {
                    if std::env::var(k).is_err() {
                        std::env::set_var(k, v);
                    }
                }
                let table =
                    std::env::var("TABLE_NAME").unwrap_or_else(|_| "adventure-sketch".into());
                let s = DynamoStore::connect(&table, Some(&endpoint)).await;
                s.ensure_table()
                    .await
                    .expect("cannot create or reach the DynamoDB table");
                println!("store: DynamoDB {endpoint} table {table}");
                let client = s.client().clone();
                (
                    Arc::new(s) as Arc<dyn adventure_sketch_domain::store::Store>,
                    Some((client, table)),
                )
            }
            None => {
                println!("store: in memory (set DYNAMODB_ENDPOINT to persist)");
                (
                    Arc::new(MemStore::new()) as Arc<dyn adventure_sketch_domain::store::Store>,
                    None,
                )
            }
        };
    let app = Arc::new(local_app(store, ddb).await.expect("cannot build the app"));
    let port = std::env::var("PORT").unwrap_or_else(|_| "3001".into());
    let host = std::env::var("BIND_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    if host != "127.0.0.1" {
        println!("WARNING: BIND_HOST={host} exposes the dev auth bypass beyond this machine");
    }
    let listener = tokio::net::TcpListener::bind(format!("{host}:{port}"))
        .await
        .unwrap();
    println!("adventure-sketch-local listening on {host}:{port}");
    axum::serve(listener, dev_router(app)).await.unwrap();
}
