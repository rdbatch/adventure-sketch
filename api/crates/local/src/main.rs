#[tokio::main]
async fn main() {
    let port = std::env::var("PORT").unwrap_or_else(|_| "3001".into());
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await.unwrap();
    println!("triplan-local listening on :{port}");
    axum::serve(listener, triplan_lambda::router()).await.unwrap();
}
