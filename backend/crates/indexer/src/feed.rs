//! Optional realtime trigger: Yellowstone gRPC account stream (CLEAVE_GRPC_ENDPOINT).
//! MagicBlock's geyser only serves PROCESSED commitment; owner filters must not include system-owned accounts.

use std::collections::HashMap;

use anyhow::Result;
use cleave_backend_core::config::program_id;
use futures_util::StreamExt;
use solana_address::Address;
use tokio::sync::mpsc;
use yellowstone_grpc_client::{ClientTlsConfig, GeyserGrpcClient};
use yellowstone_grpc_proto::geyser::{
    subscribe_update::UpdateOneof, CommitmentLevel, SubscribeRequest,
    SubscribeRequestFilterAccounts,
};

pub async fn grpc_loop(endpoint: String, tx: mpsc::Sender<Address>) {
    loop {
        if let Err(e) = run(&endpoint, &tx).await {
            tracing::warn!(err = %e, "grpc account stream dropped; reconnecting");
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
}

async fn run(endpoint: &str, tx: &mpsc::Sender<Address>) -> Result<()> {
    let mut client = GeyserGrpcClient::build_from_shared(endpoint.to_string())?
        .tls_config(ClientTlsConfig::new().with_native_roots())?
        .connect()
        .await?;

    let mut accounts = HashMap::new();
    accounts.insert(
        "cleave".to_string(),
        SubscribeRequestFilterAccounts {
            account: vec![],
            owner: vec![program_id().to_string()],
            filters: vec![],
            nonempty_txn_signature: None,
        },
    );
    let request = SubscribeRequest {
        accounts,
        commitment: Some(CommitmentLevel::Processed as i32),
        ..Default::default()
    };

    let (_sink, mut stream) = client.subscribe_with_request(Some(request)).await?;
    tracing::info!(endpoint, "grpc account stream connected");

    while let Some(update) = stream.next().await {
        let update = update?;
        if let Some(UpdateOneof::Account(acc)) = update.update_oneof {
            if let Some(info) = acc.account {
                if let Ok(key) = Address::try_from(info.pubkey.as_slice()) {
                    // Drop on backpressure: the periodic pass reconciles.
                    let _ = tx.try_send(key);
                }
            }
        }
    }
    Ok(())
}
