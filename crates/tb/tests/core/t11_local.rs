use std::net::{IpAddr, Ipv4Addr};

#[tokio::test]
async fn r9_server_binds_loopback_only() {
    let listener = tb::server::bind(0).await.unwrap();
    assert_eq!(
        listener.local_addr().unwrap().ip(),
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    );
}
