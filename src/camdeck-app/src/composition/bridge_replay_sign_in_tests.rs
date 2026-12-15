use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use camdeck_core::sync::lock;
use secrecy::ExposeSecret;

use super::*;

fn field(name: &str, kind: FieldKind) -> LoginField {
    LoginField {
        name: name.into(),
        label: name.into(),
        kind,
        image: None,
    }
}

fn ezviz_fields() -> Vec<LoginField> {
    vec![
        field("account", FieldKind::Text),
        field("password", FieldKind::Secret),
        field("region", FieldKind::Text),
    ]
}

fn ask(fields: Vec<LoginField>, error: Option<&str>) -> LoginStep {
    LoginStep::UserInput {
        login_id: "login-1".into(),
        fields,
        error: error.map(str::to_owned),
    }
}

/// A vendor that answers the first submit with `answer` and counts every call.
struct Fake {
    answer: LoginStep,
    starts: AtomicUsize,
    submits: AtomicUsize,
    cancels: AtomicUsize,
    sent: Mutex<Vec<(String, String, bool)>>,
    /// Values handed to the log redactor, in order.
    redacted: Mutex<Vec<String>>,
    /// How many values were redacted when the submit went out.
    redacted_at_submit: AtomicUsize,
}

impl Fake {
    fn new(answer: LoginStep) -> Fake {
        Fake {
            answer,
            starts: AtomicUsize::new(0),
            submits: AtomicUsize::new(0),
            cancels: AtomicUsize::new(0),
            sent: Mutex::new(Vec::new()),
            redacted: Mutex::new(Vec::new()),
            redacted_at_submit: AtomicUsize::new(0),
        }
    }
}

impl SignIn for Fake {
    fn start(&self) -> BoxFuture<'_, Result<LoginStep, Error>> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(ask(ezviz_fields(), None)) })
    }

    fn submit<'a>(
        &'a self,
        _login_id: &'a str,
        values: BTreeMap<String, SecretString>,
        secret_fields: &'a HashSet<String>,
    ) -> BoxFuture<'a, Result<LoginStep, Error>> {
        self.submits.fetch_add(1, Ordering::SeqCst);
        let redacted = lock(&self.redacted).len();
        self.redacted_at_submit.store(redacted, Ordering::SeqCst);
        let mut sent = lock(&self.sent);
        for (k, v) in values {
            let secret = secret_fields.contains(&k);
            sent.push((k, v.expose_secret().to_owned(), secret));
        }
        Box::pin(async { Ok(self.answer.clone()) })
    }

    fn cancel<'a>(&'a self, _login_id: &'a str) -> BoxFuture<'a, ()> {
        self.cancels.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }

    fn redact(&self, value: &SecretString) {
        lock(&self.redacted).push(value.expose_secret().to_owned());
    }
}

fn fake_values(region: &str) -> HashMap<String, SecretString> {
    [
        ("account", "fake-user"),
        ("password", "FAKE-PASSWORD"),
        ("region", region),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), SecretString::from(v)))
    .collect()
}

fn run(fake: &Fake, values: HashMap<String, SecretString>) -> Outcome {
    let tokio = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("tokio");
    tokio.block_on(sign_in_once(fake, values))
}

fn done() -> LoginStep {
    LoginStep::Complete {
        login_id: "login-1".into(),
        account_id: "ezv-12b2ace6cd5e".into(),
        display_name: None,
        credentials: BTreeMap::new(),
    }
}

#[test]
fn a_pulled_sign_in_starts_once_and_submits_the_stored_values_once() {
    let fake = Fake::new(done());
    assert!(matches!(run(&fake, fake_values("")), Outcome::Done));
    assert_eq!(fake.starts.load(Ordering::SeqCst), 1);
    assert_eq!(fake.submits.load(Ordering::SeqCst), 1);
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 0);
    let mut sent = lock(&fake.sent).clone();
    sent.sort();
    let want = [
        ("account", "fake-user", false),
        ("password", "FAKE-PASSWORD", true),
        ("region", "", false),
    ];
    let want: Vec<_> = (want.iter())
        .map(|(k, v, s)| ((*k).to_owned(), (*v).to_owned(), *s))
        .collect();
    assert_eq!(sent, want);
}

#[test]
fn an_sms_code_or_a_captcha_goes_to_the_dialog_without_a_second_submit() {
    for extra in [
        field("smsCode", FieldKind::Text),
        field("captcha", FieldKind::Captcha),
    ] {
        let fake = Fake::new(ask(vec![extra], None));
        assert!(matches!(run(&fake, fake_values("")), Outcome::Verify(_)));
        assert_eq!(fake.submits.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn refused_values_fail_after_one_submit_and_end_the_sign_in() {
    let fake = Fake::new(ask(ezviz_fields(), Some("wrong password")));
    let outcome = run(&fake, fake_values(""));
    assert!(
        matches!(outcome, Outcome::Failed { retry: false }),
        "{outcome:?}"
    );
    assert_eq!(fake.submits.load(Ordering::SeqCst), 1);
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 1);
}

#[test]
fn the_account_and_password_are_masked_in_the_log_before_they_are_sent() {
    for answer in [done(), ask(ezviz_fields(), Some("wrong password"))] {
        let fake = Fake::new(answer);
        run(&fake, fake_values("apiieu.ezvizlife.com"));
        let mut redacted = lock(&fake.redacted).clone();
        redacted.sort();
        assert_eq!(
            redacted,
            ["FAKE-PASSWORD", "fake-user"],
            "the region is no secret"
        );
        assert_eq!(fake.redacted_at_submit.load(Ordering::SeqCst), 2);
    }
}

#[test]
fn only_a_passing_fault_is_tried_again() {
    for passing in ["offline", "timeout", "rate_limited", "not_ready"] {
        assert!(retryable(passing), "{passing}");
    }
    for lasting in [
        "refused",
        "auth",
        "field_missing",
        "unexpected_step",
        "1013",
        "other",
    ] {
        assert!(!retryable(lasting), "{lasting}");
    }
}

#[test]
fn a_missing_value_sends_nothing() {
    let fake = Fake::new(done());
    let mut values = fake_values("");
    values.remove("password");
    assert!(matches!(
        run(&fake, values),
        Outcome::Failed { retry: false }
    ));
    assert_eq!(fake.submits.load(Ordering::SeqCst), 0);
    assert_eq!(fake.cancels.load(Ordering::SeqCst), 1);
}

#[test]
fn a_failure_is_named_by_its_code_and_never_by_its_message() {
    let vendor = Error::Vendor {
        code: "1013".into(),
        message: "fake-user FAKE-PASSWORD".into(),
    };
    assert_eq!(code(&vendor), "1013");
    assert_eq!(code(&Error::Protocol("fake-user".into())), "protocol");
    assert_eq!(code(&Error::Auth { user_action: true }), "auth");
}
