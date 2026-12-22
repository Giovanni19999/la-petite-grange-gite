//! Shared helpers of the acceptance tests: a disposable `MariaDB` container (requires
//! Docker), the full router and HTTP helpers.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc, dead_code)] // each test file uses part of it

pub mod fake_beds24;
pub mod fake_stripe;

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, header};
use axum::response::Response;
use gite_api::application::auth::LoginThrottle;
use gite_api::application::bookings::BookingService;
use gite_api::application::channel_manager::ChannelManagerService;
use gite_api::application::contact::ContactService;
use gite_api::application::guest_data::GuestDataService;
use gite_api::application::media::MediaSettings;
use gite_api::application::messaging::MessagingService;
use gite_api::application::reviews::ReviewService;
use gite_api::config::{
    Beds24Config, BookingConfig, ChannelManagerProvider, ContactConfig, PaymentProvider, Secret,
    StripeConfig,
};
use gite_api::domain::auth::{Password, SessionPolicy};
use gite_api::domain::media::{ImageSettings, UploadLimits};
use gite_api::http::router;
use gite_api::infrastructure::mariadb::migrate;
use gite_api::infrastructure::memory_senders::{MemoryMailer, MemorySms};
use gite_api::wiring::{self, Senders};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::MySqlPool;
use std::sync::Arc;
use testcontainers_modules::mariadb::Mariadb;
use testcontainers_modules::testcontainers::ContainerAsync;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use time::Duration;
use tower::ServiceExt;

pub const EMAIL: &str = "proprio@example.test";
pub const PASSWORD: &str = "correct horse battery";
/// Address of the site in the links of the messages.
pub const SITE_URL: &str = "https://gite.example.test";

pub struct TestApp {
    router: axum::Router,
    _container: ContainerAsync<Mariadb>,
    /// Media files of this test (deleted with the app).
    pub media_dir: tempfile::TempDir,
    /// Emails and SMS "sent" (F025), when started with the fake senders.
    pub mailer: MemoryMailer,
    pub sms: MemorySms,
    /// Sending use cases, to run a round of the background task by hand.
    pub messaging: Arc<MessagingService>,
    /// Booking use cases, to run the deposit check by hand (F007).
    pub bookings: Arc<BookingService>,
    /// Contact form use cases, to forget the old messages by hand (F017).
    pub contact: Arc<ContactService>,
    /// Review use cases, to remind of the waiting ones by hand (F015).
    pub reviews: Arc<ReviewService>,
    /// Exchanges with the platforms, to run a round of the background task by hand (F013).
    pub channels: Arc<ChannelManagerService>,
    /// Retention of the guests' data, to anonymise by hand (F018).
    pub guest_data: Arc<GuestDataService>,
    pub pool: MySqlPool,
}

impl TestApp {
    /// Starts `MariaDB`, applies the migrations (with the seed pages) and creates the owner;
    /// emails and SMS are kept in memory.
    pub async fn start() -> Self {
        Self::start_paying(PaymentProvider::None).await
    }

    /// Same as [`TestApp::start`], with the Beds24 playing at `address` (F013).
    pub async fn start_with_beds24(address: &str, trial: bool) -> Self {
        let channels = if trial {
            ChannelManagerProvider::Beds24Trial
        } else {
            ChannelManagerProvider::Beds24(Beds24Config {
                refresh_token: Secret::new(fake_beds24::REFRESH_TOKEN),
                room_id: fake_beds24::ROOM_ID,
                base_url: address.to_owned(),
            })
        };
        Self::start_in_memory(PaymentProvider::None, channels).await
    }

    /// Same as [`TestApp::start`], paid online at the Stripe playing at `address` (F027).
    pub async fn start_with_stripe(address: &str) -> Self {
        Self::start_paying(PaymentProvider::Stripe(StripeConfig {
            secret_key: Secret::new(fake_stripe::SECRET_KEY),
            webhook_secret: Some(Secret::new(fake_stripe::WEBHOOK_SECRET)),
            base_url: address.to_owned(),
        }))
        .await
    }

    async fn start_paying(provider: PaymentProvider) -> Self {
        Self::start_in_memory(provider, ChannelManagerProvider::None).await
    }

    async fn start_in_memory(provider: PaymentProvider, channels: ChannelManagerProvider) -> Self {
        let mailer = MemoryMailer::default();
        let sms = MemorySms::default();
        let senders = Senders {
            mailer: Arc::new(mailer.clone()),
            sms: Arc::new(sms.clone()),
        };
        let mut app = Self::start_app(senders, provider, channels).await;
        app.mailer = mailer;
        app.sms = sms;
        app
    }

    /// Same as [`TestApp::start`] with the given senders (real SMTP, fake Brevo…).
    pub async fn start_with(senders: Senders) -> Self {
        Self::start_app(senders, PaymentProvider::None, ChannelManagerProvider::None).await
    }

    /// Same as [`TestApp::start`], with search engines let in (F028, `SEARCH_INDEXING=true`).
    pub async fn start_indexed() -> Self {
        let senders = Senders {
            mailer: Arc::new(MemoryMailer::default()),
            sms: Arc::new(MemorySms::default()),
        };
        Self::start_full(
            senders,
            PaymentProvider::None,
            ChannelManagerProvider::None,
            true,
        )
        .await
    }

    async fn start_app(
        senders: Senders,
        payment_provider: PaymentProvider,
        channel_manager: ChannelManagerProvider,
    ) -> Self {
        Self::start_full(senders, payment_provider, channel_manager, false).await
    }

    async fn start_full(
        senders: Senders,
        payment_provider: PaymentProvider,
        channel_manager: ChannelManagerProvider,
        search_indexing: bool,
    ) -> Self {
        let container = Mariadb::default().start().await.unwrap();
        let host = container.get_host().await.unwrap();
        let port = container.get_host_port_ipv4(3306).await.unwrap();
        let pool = MySqlPool::connect(&format!("mysql://root@{host}:{port}/test"))
            .await
            .unwrap();
        migrate(&pool).await.unwrap();

        let policy = SessionPolicy {
            max_age: Duration::days(30),
            idle_timeout: Duration::days(7),
        };
        let throttle = LoginThrottle {
            max_failures: 5,
            window: Duration::minutes(15),
        };
        wiring::admin_accounts(&pool)
            .unwrap()
            .create(EMAIL, &Password::new(PASSWORD))
            .await
            .unwrap();
        let media_dir = tempfile::tempdir().unwrap();
        let media = MediaSettings {
            limits: UploadLimits {
                max_file_bytes: 2 * 1024 * 1024,
                max_files: 5,
                max_pixels: 4_000_000,
            },
            images: ImageSettings {
                widths: vec![32, 64, 1920],
                quality: 80.0,
            },
            public_url: "/uploads".to_owned(),
        };
        let mut state = wiring::app_state(
            &pool,
            &wiring::StateSettings {
                policy,
                throttle,
                media_dir: media_dir.path().to_path_buf(),
                media,
                availability_max_days: 400,
                bookings: BookingConfig {
                    payment_provider,
                    site_url: SITE_URL.to_owned(),
                    max_attempts: 5,
                    attempt_window: Duration::minutes(60),
                },
                contact: ContactConfig {
                    max_messages: 3,
                    window: Duration::minutes(60),
                },
                channel_manager,
                search_indexing,
            },
            senders,
        )
        .unwrap();
        state.serve_media_dir = Some(media_dir.path().join("public"));

        Self {
            messaging: state.messaging.clone(),
            bookings: state.bookings.clone(),
            contact: state.contact.clone(),
            reviews: state.reviews.clone(),
            channels: state.channels.clone(),
            guest_data: state.guest_data.clone(),
            router: router(state),
            _container: container,
            media_dir,
            mailer: MemoryMailer::default(),
            sms: MemorySms::default(),
            pool,
        }
    }

    pub async fn send(&self, request: Request<Body>) -> Response {
        let mut request = request;
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([192, 0, 2, 1], 50000))));
        self.router.clone().oneshot(request).await.unwrap()
    }

    /// Tourist tax rate of every night (F011).
    pub async fn set_tax_rate(&self, cookie: &str, per_adult_night: u64, additional_bp: u16) {
        let response = self
            .send_json(
                "PUT",
                "/api/admin/tourist-tax/rates/2020-01-01",
                Some(cookie),
                &json!({ "per_adult_night": per_adult_night, "additional_bp": additional_bp }),
            )
            .await;
        assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);
    }

    pub async fn login(&self, email: &str, password: &str) -> Response {
        self.send(
            Request::post("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "email": email, "password": password }).to_string(),
                ))
                .unwrap(),
        )
        .await
    }

    /// Logs the owner in and returns the `Cookie` header value.
    pub async fn owner_cookie(&self) -> String {
        let response = self.login(EMAIL, PASSWORD).await;
        cookie_pair(&set_cookie(&response).unwrap())
    }

    pub async fn me(&self, cookie: Option<&str>) -> Response {
        let mut request = Request::get("/api/auth/me");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::empty()).unwrap()).await
    }

    pub async fn get(&self, uri: &str, cookie: Option<&str>) -> Response {
        let mut request = Request::get(uri);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::empty()).unwrap()).await
    }

    pub async fn send_json(
        &self,
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        body: &Value,
    ) -> Response {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }
}

pub fn set_cookie(response: &Response) -> Option<String> {
    response
        .headers()
        .get(header::SET_COOKIE)
        .map(|value| value.to_str().unwrap().to_owned())
}

/// `name=value` part of a `Set-Cookie` header, to send back as a `Cookie` header.
pub fn cookie_pair(set_cookie: &str) -> String {
    set_cookie.split(';').next().unwrap().to_owned()
}

pub async fn json_body(response: Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}
