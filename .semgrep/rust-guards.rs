// Test cases for rust-guards.yaml. `semgrep --test .semgrep/` checks that every `ruleid:` line
// is found and every `ok:` line is not. All values are fake.

fn tls(builder: reqwest::ClientBuilder) {
    // ruleid: rust-no-invalid-certs
    let _ = builder.danger_accept_invalid_certs(true);
    // ruleid: rust-no-invalid-certs
    let _ = builder.danger_accept_invalid_hostnames(true);
    // ruleid: rust-no-invalid-certs
    let _ = builder.danger_accept_invalid_certs(insecure);
    // ok: rust-no-invalid-certs
    let _ = builder.danger_accept_invalid_certs(false);
}

fn rustls_cfg(config: rustls::ClientConfig, verifier: Arc<NoVerify>) {
    // ruleid: rust-no-invalid-certs
    config.dangerous().set_certificate_verifier(verifier);
    // ok: rust-no-invalid-certs
    let _ = config.alpn_protocols.len();
}

fn logs(password: &SecretString) {
    // ruleid: rust-no-secret-in-log
    tracing::info!("password is {}", password.expose_secret());
    // ruleid: rust-no-secret-in-log
    println!("{}", password.expose_secret());
    // ruleid: rust-no-secret-in-log
    panic!("bad password {}", password.expose_secret());
    // ok: rust-no-secret-in-log
    let body = format!("pwd={}", password.expose_secret());
    // ok: rust-no-secret-in-log
    tracing::info!("password set");
}

fn child(token: &SecretString) {
    let mut cmd = std::process::Command::new("helper.exe");
    // ruleid: rust-no-secret-in-child-process
    cmd.arg(token.expose_secret());
    // ruleid: rust-no-secret-in-child-process
    cmd.env("TOKEN", token.expose_secret());
    // ok: rust-no-secret-in-child-process
    cmd.arg("--stdin");
}
