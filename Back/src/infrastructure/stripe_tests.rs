#![allow(clippy::unwrap_used)] // a failure is a test failure

use super::*;

const SECRET: &str = "whsec_test_only";
const NOW: i64 = 1_800_000_000;

fn sign(secret: &str, at: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(at.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    hex::encode(mac.finalize().into_bytes())
}

fn gateway(webhook_secret: Option<&str>) -> StripeGateway {
    StripeGateway::new(&StripeConfig {
        secret_key: Secret::new("sk_test_only"),
        webhook_secret: webhook_secret.map(Secret::new),
        base_url: "http://127.0.0.1:9".to_owned(),
    })
    .unwrap()
}

fn now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(NOW).unwrap()
}

#[test]
fn f027_s02_only_signed_and_recent_webhooks_are_read() {
    let body = br#"{"type":"checkout.session.completed","data":{"object":{"id":"cs_test_1"}}}"#;
    let good = format!("t={NOW},v1={}", sign(SECRET, NOW, body));
    let read = |signature: &str, body: &[u8]| {
        gateway(Some(SECRET)).webhook_session(signature, body, now())
    };
    assert_eq!(read(&good, body), Ok(Some("cs_test_1".to_owned())));
    // While the secret is being changed, one of several signatures is enough.
    let rolled = format!("t={NOW},v0=00,v1=00ff,v1={}", sign(SECRET, NOW, body));
    assert_eq!(read(&rolled, body), Ok(Some("cs_test_1".to_owned())));

    let wrong = format!("t={NOW},v1={}", sign("whsec_other", NOW, body));
    let changed = br#"{"type":"checkout.session.completed","data":{"object":{"id":"cs_test_2"}}}"#;
    let old = NOW - WEBHOOK_TOLERANCE - 1;
    let late = format!("t={old},v1={}", sign(SECRET, old, body));
    let moved = format!("t={NOW},v1={}", sign(SECRET, old, body));
    for (signature, body) in [
        (wrong.as_str(), &body[..]),
        (&good, &changed[..]),
        (&late, &body[..]),
        (&moved, &body[..]),
        ("", &body[..]),
        ("t=abc,v1=00", &body[..]),
    ] {
        assert_eq!(read(signature, body), Err(WebhookRefused), "{signature}");
    }
    // Without a secret (sandbox only), no webhook is accepted.
    assert_eq!(
        gateway(None).webhook_session(&good, body, now()),
        Err(WebhookRefused)
    );
}

#[test]
fn f027_other_events_are_ignored() {
    let body = br#"{"type":"charge.refunded","data":{"object":{"id":"ch_1"}}}"#;
    let signature = format!("t={NOW},v1={}", sign(SECRET, NOW, body));
    assert_eq!(
        gateway(Some(SECRET)).webhook_session(&signature, body, now()),
        Ok(None)
    );
}

#[test]
fn f027_s02_a_complete_page_is_paid_only_when_stripe_says_so() {
    let state = |status: &str, payment_status: &str, intent: Option<&str>| {
        state_of(Session {
            id: "cs_1".to_owned(),
            url: None,
            status: Some(status.to_owned()),
            payment_status: Some(payment_status.to_owned()),
            payment_intent: intent.map(ToOwned::to_owned),
        })
    };
    assert_eq!(
        state("complete", "paid", Some("pi_1")),
        Ok(CheckoutState::Paid {
            reference: "pi_1".to_owned()
        })
    );
    assert_eq!(
        state("complete", "unpaid", Some("pi_1")),
        Ok(CheckoutState::Processing)
    );
    assert_eq!(state("open", "unpaid", None), Ok(CheckoutState::Open));
    assert_eq!(state("expired", "unpaid", None), Ok(CheckoutState::Closed));
    assert_eq!(
        state("something", "unpaid", None),
        Err(GatewayError::Unavailable)
    );
}

#[test]
fn f027_s09_refusals_are_explained_and_outages_are_not() {
    assert_eq!(
        refusal(
            StatusCode::BAD_REQUEST,
            "charge_already_refunded".to_owned()
        )
        .to_string(),
        "Stripe a refusé l'opération (charge_already_refunded)"
    );
    for status in [
        StatusCode::UNAUTHORIZED,
        StatusCode::TOO_MANY_REQUESTS,
        StatusCode::BAD_GATEWAY,
    ] {
        assert_eq!(
            refusal(status, String::new()),
            GatewayError::Unavailable,
            "{status}"
        );
    }
}

/// Contract test against Stripe's sandbox, on demand:
/// `STRIPE_TEST_KEY=sk_test_… cargo test --lib stripe_contract -- --ignored`.
#[tokio::test]
#[ignore = "needs a Stripe sandbox key and the network"]
async fn f027_stripe_contract() {
    let key = std::env::var("STRIPE_TEST_KEY").unwrap();
    assert!(
        key.starts_with("sk_test_") || key.starts_with("rk_test_"),
        "sandbox key only"
    );
    let stripe = StripeGateway::new(&StripeConfig {
        secret_key: Secret::new(key),
        webhook_secret: None,
        base_url: "https://api.stripe.com".to_owned(),
    })
    .unwrap();
    let page = stripe
        .open(&Checkout {
            amount: 12_345,
            reference: "LPG-TEST-0001".to_owned(),
            description: "Test du contrat".to_owned(),
            email: "lea@example.com".to_owned(),
            lang: Lang::Fr,
            success_url: "https://example.com/?payment=done".to_owned(),
            cancel_url: "https://example.com/?payment=cancelled".to_owned(),
            expires_at: OffsetDateTime::now_utc() + time::Duration::minutes(31),
        })
        .await
        .unwrap();
    assert!(page.url.starts_with("https://"));
    assert_eq!(stripe.state(&page.session).await, Ok(CheckoutState::Open));
    stripe.close(&page.session).await.unwrap();
    assert_eq!(stripe.state(&page.session).await, Ok(CheckoutState::Closed));
    assert!(matches!(
        stripe.close(&page.session).await,
        Err(GatewayError::Refused { .. })
    ));
}
