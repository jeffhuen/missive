//! Regression tests verifying `Debug` implementations across public mailers,
//! builders, `EmailClient`, and preview types redact secrets, URLs, nonces, and PII.

use std::sync::Arc;
use std::time::Duration;

use missive::preview::core::{
    self, EmailListItem, EmailListResponse, PreviewConfig, ProviderOption,
};
use missive::preview::{PreviewServer, PreviewServerHandle};
use missive::providers::{
    AmazonSesMailer, BrevoMailer, GmailMailer, JmapMailer, LocalMailer, LoggerMailer,
    LoggerVerbosity, MailgunMailer, MailjetMailer, MailtrapMailer, PostmarkMailer,
    ProtonBridgeMailer, ResendMailer, SendGridCompression, SendGridMailer, SmtpMailer,
    SocketLabsMailer, TlsMode, UnsentMailer,
};
use missive::{Attachment, Email, EmailClient, Mailer, MemoryStorage};

const URL_USER: &str = "proxy_user_sentinel";
const URL_PASS: &str = "proxy_pass_sentinel";
const URL_TOKEN: &str = "query_token_sentinel";

fn secret_url() -> String {
    format!("https://{URL_USER}:{URL_PASS}@proxy.invalid/api?token={URL_TOKEN}")
}

fn assert_redacted(formatted: &str, secrets: &[&str]) {
    for secret in secrets {
        assert!(
            !formatted.contains(secret),
            "Debug output leaked {secret:?}: {formatted}"
        );
    }
}

#[test]
fn downstream_app_state_can_derive_debug_with_concrete_and_dyn_email_clients() {
    #[derive(Debug)]
    struct AppState {
        concrete_client: EmailClient<ResendMailer>,
        env_client: EmailClient<Arc<dyn Mailer>>,
        logger: LoggerMailer,
        local: LocalMailer,
        preview: Option<PreviewServerHandle>,
    }

    let env_client = EmailClient::from_env_with(|key| match key {
        "EMAIL_PROVIDER" => Some("resend".to_string()),
        "RESEND_API_KEY" => Some("re_env_secret_key".to_string()),
        "EMAIL_FROM" => Some("env-sender-pii@example.com".to_string()),
        _ => None,
    })
    .unwrap();

    let state = AppState {
        concrete_client: EmailClient::new(
            ResendMailer::new("re_super_secret_key").base_url(secret_url()),
        )
        .with_default_from("default-sender-pii@example.com"),
        env_client,
        logger: LoggerMailer::new().verbosity(LoggerVerbosity::Full),
        local: LocalMailer::new(),
        preview: None,
    };

    let formatted = format!("{state:?}");
    assert!(state.preview.is_none());
    let _ = (
        state.concrete_client.mailer(),
        state.env_client.mailer().provider_name(),
        &state.logger,
        &state.local,
    );
    assert!(formatted.contains("EmailClient"), "{formatted}");
    assert!(formatted.contains("ResendMailer"), "{formatted}");
    assert!(formatted.contains("has_default_from: true"), "{formatted}");
    assert_redacted(
        &formatted,
        &[
            "re_super_secret_key",
            "re_env_secret_key",
            "default-sender-pii@example.com",
            "env-sender-pii@example.com",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );
}

#[test]
fn http_mailers_debug_redacts_credentials_and_base_urls() {
    let url = secret_url();

    let resend = format!(
        "{:?}",
        ResendMailer::new("re_secret_123").base_url(url.clone())
    );
    assert!(resend.contains("ResendMailer"), "{resend}");
    assert_redacted(&resend, &["re_secret_123", URL_USER, URL_PASS, URL_TOKEN]);

    let unsent = format!(
        "{:?}",
        UnsentMailer::new("un_secret_123").base_url(url.clone())
    );
    assert!(unsent.contains("UnsentMailer"), "{unsent}");
    assert_redacted(&unsent, &["un_secret_123", URL_USER, URL_PASS, URL_TOKEN]);

    let postmark = format!(
        "{:?}",
        PostmarkMailer::new("pm_secret_123").base_url(url.clone())
    );
    assert!(postmark.contains("PostmarkMailer"), "{postmark}");
    assert_redacted(&postmark, &["pm_secret_123", URL_USER, URL_PASS, URL_TOKEN]);

    let sendgrid = format!(
        "{:?}",
        SendGridMailer::new("sg_secret_123")
            .base_url(url.clone())
            .compression(SendGridCompression::Gzip)
    );
    assert!(sendgrid.contains("SendGridMailer"), "{sendgrid}");
    assert!(sendgrid.contains("Gzip"), "{sendgrid}");
    assert_redacted(&sendgrid, &["sg_secret_123", URL_USER, URL_PASS, URL_TOKEN]);

    let brevo = format!(
        "{:?}",
        BrevoMailer::new("br_secret_123").base_url(url.clone())
    );
    assert!(brevo.contains("BrevoMailer"), "{brevo}");
    assert_redacted(&brevo, &["br_secret_123", URL_USER, URL_PASS, URL_TOKEN]);

    let mailgun = format!(
        "{:?}",
        MailgunMailer::new("mg_secret_123", "mg.example.com").base_url(url.clone())
    );
    assert!(mailgun.contains("MailgunMailer"), "{mailgun}");
    assert!(mailgun.contains("mg.example.com"), "{mailgun}");
    assert_redacted(&mailgun, &["mg_secret_123", URL_USER, URL_PASS, URL_TOKEN]);

    let ses = format!(
        "{:?}",
        AmazonSesMailer::new("us-west-2", "AKIA_SECRET_ID", "aws_secret_access_key")
            .host(url.clone())
            .ses_source("ses-source-pii@example.com")
            .ses_source_arn("arn:aws:ses:us-west-2:123456789012:identity/secret")
            .ses_from_arn("arn:aws:ses:us-west-2:123456789012:identity/from")
            .ses_return_path_arn("arn:aws:ses:us-west-2:123456789012:identity/return")
    );
    assert!(ses.contains("AmazonSesMailer"), "{ses}");
    assert!(ses.contains("us-west-2"), "{ses}");
    assert!(ses.contains("has_ses_source: true"), "{ses}");
    assert_redacted(
        &ses,
        &[
            "AKIA_SECRET_ID",
            "aws_secret_access_key",
            "ses-source-pii@example.com",
            "123456789012",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );

    let mailtrap = format!(
        "{:?}",
        MailtrapMailer::new("mt_secret_123")
            .sandbox_inbox_id("424242")
            .base_url(url.clone())
    );
    assert!(mailtrap.contains("MailtrapMailer"), "{mailtrap}");
    assert!(mailtrap.contains("424242"), "{mailtrap}");
    assert_redacted(&mailtrap, &["mt_secret_123", URL_USER, URL_PASS, URL_TOKEN]);

    let mailjet = format!(
        "{:?}",
        MailjetMailer::new("mj_key_secret", "mj_secret_val").base_url(url.clone())
    );
    assert!(mailjet.contains("MailjetMailer"), "{mailjet}");
    assert_redacted(
        &mailjet,
        &[
            "mj_key_secret",
            "mj_secret_val",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );

    let socketlabs = format!(
        "{:?}",
        SocketLabsMailer::new("98765", "sl_secret_123").base_url(url.clone())
    );
    assert!(socketlabs.contains("SocketLabsMailer"), "{socketlabs}");
    assert!(socketlabs.contains("98765"), "{socketlabs}");
    assert_redacted(
        &socketlabs,
        &["sl_secret_123", URL_USER, URL_PASS, URL_TOKEN],
    );

    let gmail = format!(
        "{:?}",
        GmailMailer::new("ya29_secret_oauth_token").base_url(url)
    );
    assert!(gmail.contains("GmailMailer"), "{gmail}");
    assert_redacted(
        &gmail,
        &["ya29_secret_oauth_token", URL_USER, URL_PASS, URL_TOKEN],
    );
}

#[test]
fn smtp_protonbridge_and_jmap_builders_and_mailers_redact_secrets_and_hosts() {
    let url = secret_url();

    let smtp_builder = SmtpMailer::new(&url, 587)
        .credentials("smtp_user_secret", "smtp_pass_secret")
        .tls(TlsMode::None)
        .timeout(Duration::from_secs(12));
    let smtp_builder_dbg = format!("{smtp_builder:?}");
    assert!(
        smtp_builder_dbg.contains("SmtpBuilder"),
        "{smtp_builder_dbg}"
    );
    assert!(
        smtp_builder_dbg.contains("host: \"[REDACTED]\""),
        "{smtp_builder_dbg}"
    );
    assert_redacted(
        &smtp_builder_dbg,
        &[
            "smtp_user_secret",
            "smtp_pass_secret",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );

    let smtp_mailer = smtp_builder.build().unwrap();
    let smtp_mailer_dbg = format!("{smtp_mailer:?}");
    assert!(smtp_mailer_dbg.contains("SmtpMailer"), "{smtp_mailer_dbg}");
    assert!(
        smtp_mailer_dbg.contains("tls: \"none\""),
        "{smtp_mailer_dbg}"
    );
    assert!(
        smtp_mailer_dbg.contains("host: \"[REDACTED]\""),
        "{smtp_mailer_dbg}"
    );
    assert_redacted(
        &smtp_mailer_dbg,
        &[
            "smtp_user_secret",
            "smtp_pass_secret",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );

    let proton_builder = ProtonBridgeMailer::new("proton_user_pii@proton.me", "bridge_pw_secret")
        .host(&url)
        .port(1025);
    let proton_builder_dbg = format!("{proton_builder:?}");
    assert!(
        proton_builder_dbg.contains("ProtonBridgeBuilder"),
        "{proton_builder_dbg}"
    );
    assert!(
        proton_builder_dbg.contains("host: \"[REDACTED]\""),
        "{proton_builder_dbg}"
    );
    assert_redacted(
        &proton_builder_dbg,
        &[
            "proton_user_pii@proton.me",
            "bridge_pw_secret",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );

    let proton_mailer = proton_builder.build().unwrap();
    let proton_mailer_dbg = format!("{proton_mailer:?}");
    assert!(
        proton_mailer_dbg.contains("ProtonBridgeMailer"),
        "{proton_mailer_dbg}"
    );
    assert_redacted(
        &proton_mailer_dbg,
        &[
            "proton_user_pii@proton.me",
            "bridge_pw_secret",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );

    let jmap_basic_builder =
        JmapMailer::new(&url).credentials("jmap_user_secret", "jmap_pass_secret");
    let jmap_basic_builder_dbg = format!("{jmap_basic_builder:?}");
    assert!(
        jmap_basic_builder_dbg.contains("JmapBuilder"),
        "{jmap_basic_builder_dbg}"
    );
    assert_redacted(
        &jmap_basic_builder_dbg,
        &[
            "jmap_user_secret",
            "jmap_pass_secret",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );

    let jmap_basic_mailer = jmap_basic_builder.build().unwrap();
    let jmap_basic_mailer_dbg = format!("{jmap_basic_mailer:?}");
    assert!(
        jmap_basic_mailer_dbg.contains("JmapMailer"),
        "{jmap_basic_mailer_dbg}"
    );
    assert_redacted(
        &jmap_basic_mailer_dbg,
        &[
            "jmap_user_secret",
            "jmap_pass_secret",
            URL_USER,
            URL_PASS,
            URL_TOKEN,
        ],
    );

    let jmap_bearer_mailer = JmapMailer::new(&url)
        .bearer_token("jmap_bearer_secret")
        .build()
        .unwrap();
    let jmap_bearer_dbg = format!("{jmap_bearer_mailer:?}");
    assert!(jmap_bearer_dbg.contains("Bearer"), "{jmap_bearer_dbg}");
    assert_redacted(
        &jmap_bearer_dbg,
        &["jmap_bearer_secret", URL_USER, URL_PASS, URL_TOKEN],
    );
}

#[tokio::test]
async fn local_mailer_and_preview_types_debug_omit_pii_secrets_nonces_and_raw_bytes() {
    let storage = MemoryStorage::shared();
    let local = LocalMailer::with_storage(Arc::clone(&storage));
    let client = EmailClient::new(local.clone()).with_default_from("sender-pii@example.com");

    let payload = b"raw-attachment-secret-payload-bytes".to_vec();
    let email = Email::new()
        .to("recipient-pii@example.com")
        .cc("cc-pii@example.com")
        .bcc("bcc-pii@example.com")
        .reply_to("reply-pii@example.com")
        .subject("Confidential Subject Line")
        .text_body("Secret text body")
        .html_body("<p>Secret html body</p>")
        .header("X-Custom-Secret", "custom-header-secret-val")
        .provider_option("security_token", "aws-session-secret-token")
        .provider_option(
            "recipient_vars",
            serde_json::json!({"recipient-vars-pii@example.com": {"name": "Alice Secret"}}),
        )
        .attachment(Attachment::from_bytes("report.bin", payload.clone()));
    client.deliver(email).await.unwrap();

    let pii_sentinels = [
        "sender-pii@example.com",
        "recipient-pii@example.com",
        "cc-pii@example.com",
        "bcc-pii@example.com",
        "reply-pii@example.com",
        "Confidential Subject Line",
        "Secret text body",
        "Secret html body",
        "custom-header-secret-val",
        "aws-session-secret-token",
        "recipient-vars-pii@example.com",
        "Alice Secret",
    ];

    let local_dbg = format!("{local:?}");
    assert!(local_dbg.contains("LocalMailer"), "{local_dbg}");
    assert!(local_dbg.contains("stored_emails: Some(1)"), "{local_dbg}");
    assert_redacted(&local_dbg, &pii_sentinels);

    let items: Vec<EmailListItem> = core::list_emails(&storage);
    assert_eq!(items.len(), 1);
    let item_dbg = format!("{:?}", items[0]);
    assert!(item_dbg.contains("EmailListItem"), "{item_dbg}");
    assert!(item_dbg.contains("to_count: 1"), "{item_dbg}");
    assert!(item_dbg.contains("attachment_count: 1"), "{item_dbg}");
    assert_redacted(&item_dbg, &pii_sentinels);

    // Individual ProviderOption entries returned by core::list_emails must also
    // omit values (such as Mailgun recipient_vars containing recipient emails).
    let recipient_vars_opt = items[0]
        .provider_options
        .iter()
        .find(|opt| opt.key == "recipient_vars")
        .expect("recipient_vars option should be present");
    let recipient_vars_dbg = format!("{recipient_vars_opt:?}");
    assert!(
        recipient_vars_dbg.contains("key: \"recipient_vars\""),
        "{recipient_vars_dbg}"
    );
    assert!(
        recipient_vars_dbg.contains("value: \"[REDACTED]\""),
        "{recipient_vars_dbg}"
    );
    assert_redacted(
        &recipient_vars_dbg,
        &["recipient-vars-pii@example.com", "Alice Secret"],
    );

    let response = EmailListResponse { data: items };
    let response_dbg = format!("{response:?}");
    assert!(response_dbg.contains("EmailListResponse"), "{response_dbg}");
    assert_redacted(&response_dbg, &pii_sentinels);

    // Direct construction of ProviderOption must redact values for every key.
    let direct_sensitive_token = ProviderOption {
        key: "security_token".into(),
        value: "direct_secret_token_value".into(),
    };
    let direct_sensitive_auth = ProviderOption {
        key: "authorization".into(),
        value: "Bearer direct_auth_secret".into(),
    };
    let direct_tag = ProviderOption {
        key: "tag".into(),
        value: "tag_value_sentinel".into(),
    };
    let token_dbg = format!("{direct_sensitive_token:?}");
    let auth_dbg = format!("{direct_sensitive_auth:?}");
    let tag_dbg = format!("{direct_tag:?}");
    assert!(token_dbg.contains("[REDACTED]"), "{token_dbg}");
    assert!(auth_dbg.contains("[REDACTED]"), "{auth_dbg}");
    assert!(tag_dbg.contains("key: \"tag\""), "{tag_dbg}");
    assert!(tag_dbg.contains("value: \"[REDACTED]\""), "{tag_dbg}");
    assert_redacted(&token_dbg, &["direct_secret_token_value"]);
    assert_redacted(&auth_dbg, &["direct_auth_secret"]);
    assert_redacted(&tag_dbg, &["tag_value_sentinel"]);

    let id = &response.data[0].id;
    let attachment = core::get_attachment(&storage, id, 0).unwrap();
    let attachment_dbg = format!("{attachment:?}");
    let formatted_bytes = format!("{payload:?}");
    assert!(
        !attachment_dbg.contains(&formatted_bytes),
        "AttachmentData Debug leaked raw byte vector: {attachment_dbg}"
    );
    assert_eq!(
        attachment_dbg,
        format!(
            "AttachmentData {{ filename: \"report.bin\", content_type: \"application/octet-stream\", data_len: {}, .. }}",
            payload.len()
        )
    );

    let preview = PreviewServer::with_config(
        "127.0.0.1:0",
        Arc::clone(&storage),
        PreviewConfig {
            script_nonce: Some("script_nonce_secret".into()),
            style_nonce: Some("style_nonce_secret".into()),
        },
    )
    .unwrap();
    let preview_dbg = format!("{preview:?}");
    assert!(preview_dbg.contains("PreviewServer"), "{preview_dbg}");
    assert!(
        preview_dbg.contains("has_script_nonce: true"),
        "{preview_dbg}"
    );
    assert!(
        preview_dbg.contains("has_style_nonce: true"),
        "{preview_dbg}"
    );
    assert_redacted(
        &preview_dbg,
        &[
            "script_nonce_secret",
            "style_nonce_secret",
            "recipient-pii@example.com",
            "Confidential Subject Line",
        ],
    );

    let handle = preview.spawn();
    let handle_dbg = format!("{handle:?}");
    assert!(handle_dbg.contains("PreviewServerHandle"), "{handle_dbg}");
    assert!(handle_dbg.contains("stopped: false"), "{handle_dbg}");
    handle.shutdown().unwrap();
}
