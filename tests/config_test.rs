//! Integration tests for environment and provider configuration.

#![cfg(feature = "full")]

use std::collections::HashMap;
use std::time::Duration;

use missive::providers::TlsMode;
use missive::{
    AmazonSesConfig, ApiKeyConfig, EmailClient, JmapAuthKind, JmapConfig, LoggerVerbosity,
    MailError, MailerConfig, MailgunConfig, MailjetConfig, MailtrapConfig, ProtonBridgeConfig,
    ResendConfig, SmtpConfig, SocketLabsConfig,
};

fn env(pairs: &[(&str, &str)]) -> impl FnMut(&str) -> Option<String> {
    let vars: HashMap<String, String> = pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect();

    move |key| vars.get(key).cloned()
}

#[test]
fn config_constructors_reject_empty_and_whitespace_values() {
    for blank in ["", "   ", "\t\n"] {
        assert!(matches!(
            ApiKeyConfig::new(blank),
            Err(MailError::Configuration(_))
        ));

        let err = ResendConfig::new(blank).unwrap_err();
        assert!(matches!(err, MailError::Configuration(_)));
        assert!(err.to_string().contains("RESEND_API_KEY"));

        assert!(matches!(
            SmtpConfig::new(blank, 587),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            SmtpConfig::new("smtp.example.com", 587)
                .unwrap()
                .with_credentials(blank, "fake-smtp-secret"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            SmtpConfig::new("smtp.example.com", 587)
                .unwrap()
                .with_credentials("alice", blank),
            Err(MailError::Configuration(_))
        ));

        assert!(matches!(
            MailgunConfig::new(blank, "mg.example.com"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            MailgunConfig::new("mg-key", blank),
            Err(MailError::Configuration(_))
        ));

        assert!(matches!(
            AmazonSesConfig::new(blank, "aws-id", "aws-secret"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            AmazonSesConfig::new("us-east-1", blank, "aws-secret"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            AmazonSesConfig::new("us-east-1", "aws-id", blank),
            Err(MailError::Configuration(_))
        ));

        assert!(matches!(
            MailtrapConfig::new(blank),
            Err(MailError::Configuration(_))
        ));

        assert!(matches!(
            MailjetConfig::new(blank, "mj-secret"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            MailjetConfig::new("mj-key", blank),
            Err(MailError::Configuration(_))
        ));

        assert!(matches!(
            SocketLabsConfig::new(blank, "sl-key"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            SocketLabsConfig::new("12345", blank),
            Err(MailError::Configuration(_))
        ));

        assert!(matches!(
            ProtonBridgeConfig::new(blank, "pb-secret"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            ProtonBridgeConfig::new("pb-user", blank),
            Err(MailError::Configuration(_))
        ));

        assert!(matches!(
            JmapConfig::with_bearer_token(blank, "jmap-token"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            JmapConfig::with_bearer_token("https://jmap.example.com", blank),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            JmapConfig::with_basic_auth(blank, "jmap-user", "jmap-pass"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            JmapConfig::with_basic_auth("https://jmap.example.com", blank, "jmap-pass"),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            JmapConfig::with_basic_auth("https://jmap.example.com", "jmap-user", blank),
            Err(MailError::Configuration(_))
        ));
    }
}

#[test]
fn config_builders_and_non_secret_accessors_work() {
    let resend = ResendConfig::new("re_fake_key")
        .unwrap()
        .with_base_url("https://resend.internal");
    assert_eq!(resend.base_url(), Some("https://resend.internal"));

    let smtp = SmtpConfig::new("smtp.example.com", 587)
        .unwrap()
        .with_tls(TlsMode::None)
        .with_timeout(Some(Duration::from_secs(12)))
        .with_credentials("alice", "fake-smtp-pass")
        .unwrap();
    assert_eq!(smtp.host(), "smtp.example.com");
    assert_eq!(smtp.port(), 587);
    assert_eq!(smtp.tls(), TlsMode::None);
    assert_eq!(smtp.timeout(), Some(Duration::from_secs(12)));
    assert!(smtp.has_credentials());
    let smtp_no_timeout = smtp.clone().with_timeout(None);
    assert_eq!(smtp_no_timeout.timeout(), None);
    assert_eq!(
        MailerConfig::Smtp(smtp)
            .into_mailer()
            .unwrap()
            .provider_name(),
        "smtp"
    );

    let mailgun = MailgunConfig::new("mg_fake_key", "mg.example.com")
        .unwrap()
        .with_base_url("https://api.eu.mailgun.net/v3");
    assert_eq!(mailgun.domain(), "mg.example.com");
    assert_eq!(mailgun.base_url(), Some("https://api.eu.mailgun.net/v3"));

    let ses = AmazonSesConfig::new("eu-west-1", "AKIAFAKE", "ses-fake-secret")
        .unwrap()
        .with_base_url("https://ses.internal");
    assert_eq!(ses.region(), "eu-west-1");
    assert_eq!(ses.base_url(), Some("https://ses.internal"));

    let mailtrap = MailtrapConfig::new("mt_fake_key")
        .unwrap()
        .with_sandbox_inbox_id("123456")
        .with_base_url("https://sandbox.internal");
    assert_eq!(mailtrap.sandbox_inbox_id(), Some("123456"));
    assert_eq!(mailtrap.base_url(), Some("https://sandbox.internal"));

    let mailjet = MailjetConfig::new("mj_fake_key", "mj_fake_secret")
        .unwrap()
        .with_base_url("https://mailjet.internal");
    assert_eq!(mailjet.base_url(), Some("https://mailjet.internal"));

    let socketlabs = SocketLabsConfig::new("98765", "sl_fake_key")
        .unwrap()
        .with_base_url("https://socketlabs.internal");
    assert_eq!(socketlabs.server_id(), "98765");
    assert_eq!(socketlabs.base_url(), Some("https://socketlabs.internal"));

    let bridge = ProtonBridgeConfig::new("bridge@proton.me", "pb_fake_pass")
        .unwrap()
        .with_host("127.0.0.1")
        .with_port(1026);
    assert_eq!(bridge.host(), Some("127.0.0.1"));
    assert_eq!(bridge.port(), Some(1026));

    let jmap_basic =
        JmapConfig::with_basic_auth("https://jmap.example.com", "jmap-user", "jmap-fake-pass")
            .unwrap();
    assert_eq!(jmap_basic.url(), "https://jmap.example.com");
    assert_eq!(jmap_basic.auth_kind(), JmapAuthKind::Basic);

    let jmap_bearer =
        JmapConfig::with_bearer_token("https://jmap.example.com", "jmap-fake-token").unwrap();
    assert_eq!(jmap_bearer.url(), "https://jmap.example.com");
    assert_eq!(jmap_bearer.auth_kind(), JmapAuthKind::BearerToken);
}

#[test]
fn config_debug_redacts_secrets_across_all_config_types() {
    let configs = [
        format!("{:?}", ApiKeyConfig::new("generic-api-secret").unwrap()),
        format!(
            "{:?}",
            MailerConfig::Resend(ResendConfig::new("resend-secret").unwrap())
        ),
        format!(
            "{:?}",
            SmtpConfig::new("smtp.example.com", 587)
                .unwrap()
                .with_credentials("alice", "smtp-password-secret")
                .unwrap()
        ),
        format!(
            "{:?}",
            MailgunConfig::new("mailgun-api-secret", "mg.example.com").unwrap()
        ),
        format!(
            "{:?}",
            AmazonSesConfig::new("us-east-1", "aws-access-secret", "aws-secret").unwrap()
        ),
        format!("{:?}", MailtrapConfig::new("mailtrap-api-secret").unwrap()),
        format!(
            "{:?}",
            MailjetConfig::new("mailjet-api-secret", "mailjet-secret-key").unwrap()
        ),
        format!(
            "{:?}",
            SocketLabsConfig::new("12345", "socketlabs-api-secret").unwrap()
        ),
        format!(
            "{:?}",
            ProtonBridgeConfig::new("bridge@proton.me", "proton-password-secret").unwrap()
        ),
        format!(
            "{:?}",
            JmapConfig::with_bearer_token("https://jmap.example.com", "jmap-bearer-secret")
                .unwrap()
        ),
        format!(
            "{:?}",
            JmapConfig::with_basic_auth("https://jmap.example.com", "user", "jmap-password-secret")
                .unwrap()
        ),
    ];

    let secrets = [
        "generic-api-secret",
        "resend-secret",
        "smtp-password-secret",
        "mailgun-api-secret",
        "aws-access-secret",
        "aws-secret",
        "mailtrap-api-secret",
        "mailjet-api-secret",
        "mailjet-secret-key",
        "socketlabs-api-secret",
        "proton-password-secret",
        "jmap-bearer-secret",
        "jmap-password-secret",
    ];

    for debug in configs {
        assert!(debug.contains("[REDACTED]"), "{debug}");
        for secret in secrets {
            assert!(!debug.contains(secret), "{debug}");
        }
    }
}

#[test]
fn config_debug_redacts_urls_with_embedded_credentials_and_queries() {
    let urls = [
        "https://alice:super_secret_pw@api.example.com/v1?token=secret_q",
        "not a url://bob:malformed_secret_pw@bad host:99999/v1?api_key=malformed_q",
    ];

    for url in urls {
        let resend = ResendConfig::new("re-key").unwrap().with_base_url(url);
        let mailgun = MailgunConfig::new("mg-key", "mg.example.com")
            .unwrap()
            .with_base_url(url);
        let ses = AmazonSesConfig::new("us-east-1", "aws-id", "aws-secret")
            .unwrap()
            .with_base_url(url);
        let mailtrap = MailtrapConfig::new("mt-key").unwrap().with_base_url(url);
        let mailjet = MailjetConfig::new("mj-key", "mj-secret")
            .unwrap()
            .with_base_url(url);
        let socketlabs = SocketLabsConfig::new("12345", "sl-key")
            .unwrap()
            .with_base_url(url);
        let jmap_basic = JmapConfig::with_basic_auth(url, "jmap-user", "jmap-pass").unwrap();
        let jmap_bearer = JmapConfig::with_bearer_token(url, "jmap-token").unwrap();

        let outputs = [
            format!("{resend:?}"),
            format!("{:?}", MailerConfig::Resend(resend)),
            format!("{mailgun:?}"),
            format!("{:?}", MailerConfig::Mailgun(mailgun)),
            format!("{ses:?}"),
            format!("{:?}", MailerConfig::AmazonSes(ses)),
            format!("{mailtrap:?}"),
            format!("{:?}", MailerConfig::Mailtrap(mailtrap)),
            format!("{mailjet:?}"),
            format!("{:?}", MailerConfig::Mailjet(mailjet)),
            format!("{socketlabs:?}"),
            format!("{:?}", MailerConfig::SocketLabs(socketlabs)),
            format!("{jmap_basic:?}"),
            format!("{:?}", MailerConfig::Jmap(jmap_basic)),
            format!("{jmap_bearer:?}"),
            format!("{:?}", MailerConfig::Jmap(jmap_bearer)),
        ];

        for debug in outputs {
            assert!(debug.contains("[REDACTED]"), "{debug}");
            for leaked in [
                "alice",
                "bob",
                "super_secret_pw",
                "secret_q",
                "malformed_secret_pw",
                "malformed_q",
                "api.example.com",
            ] {
                assert!(!debug.contains(leaked), "{debug}");
            }
        }
    }
}

#[test]
fn mailer_config_from_env_prefers_explicit_provider() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "sendgrid"),
        ("RESEND_API_KEY", "re_123"),
        ("SENDGRID_API_KEY", "sg_123"),
    ]))
    .unwrap();

    assert_eq!(config.provider_name(), "sendgrid");
}

#[test]
fn mailer_config_from_env_documents_auto_detection_order() {
    let config = MailerConfig::from_env_with(env(&[
        ("RESEND_API_KEY", "re_123"),
        ("SENDGRID_API_KEY", "sg_123"),
    ]))
    .unwrap();

    assert_eq!(config.provider_name(), "resend");
}

#[test]
fn mailer_config_from_env_accepts_explicit_mailjet_provider() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "mailjet"),
        ("MAILJET_API_KEY", "mj_api"),
        ("MAILJET_SECRET_KEY", "mj_secret"),
    ]))
    .unwrap();

    assert_eq!(config.provider_name(), "mailjet");
}

#[test]
fn mailer_config_from_env_auto_detects_mailjet_credentials() {
    let config = MailerConfig::from_env_with(env(&[
        ("MAILJET_API_KEY", "mj_api"),
        ("MAILJET_SECRET_KEY", "mj_secret"),
    ]))
    .unwrap();

    assert_eq!(config.provider_name(), "mailjet");
}

#[test]
fn mailer_config_from_env_requires_mailjet_secret_key() {
    let error = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "mailjet"),
        ("MAILJET_API_KEY", "mj_api"),
    ]))
    .unwrap_err();

    assert!(error.to_string().contains("MAILJET_SECRET_KEY"));
}

#[test]
fn mailer_config_logger_uses_verbosity_enum() {
    let brief = MailerConfig::from_env_with(env(&[("EMAIL_PROVIDER", "logger")])).unwrap();
    assert_eq!(brief.provider_name(), "logger");
    assert!(matches!(
        brief,
        MailerConfig::Logger {
            verbosity: LoggerVerbosity::Brief
        }
    ));
    assert_eq!(brief.into_mailer().unwrap().provider_name(), "logger");

    let full = MailerConfig::from_env_with(env(&[("EMAIL_PROVIDER", "logger_full")])).unwrap();
    assert_eq!(full.provider_name(), "logger_full");
    assert!(matches!(
        full,
        MailerConfig::Logger {
            verbosity: LoggerVerbosity::Full
        }
    ));
    assert_eq!(full.into_mailer().unwrap().provider_name(), "logger");
}

#[test]
fn smtp_config_from_env_parses_tls_mode() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_TLS", "none"),
    ]))
    .unwrap();

    if let MailerConfig::Smtp(config) = config {
        assert_eq!(config.tls(), TlsMode::None);
    } else {
        panic!("expected smtp config");
    }
}

#[test]
fn smtp_config_from_env_rejects_opportunistic_tls() {
    let error = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_TLS", "opportunistic"),
    ]))
    .unwrap_err();

    assert!(error.to_string().contains("silently downgrade TLS"));
}

#[test]
fn smtp_config_new_defaults_to_implicit_tls_on_port_465() {
    let config = SmtpConfig::new("smtp.example.com", 465).unwrap();

    assert_eq!(config.port(), 465);
    assert_eq!(config.tls(), TlsMode::Tls);
    assert_eq!(config.timeout(), Some(Duration::from_secs(30)));
    assert!(!config.has_credentials());
}

#[test]
fn smtp_config_new_defaults_to_starttls_on_port_587() {
    let config = SmtpConfig::new("smtp.example.com", 587).unwrap();

    assert_eq!(config.port(), 587);
    assert_eq!(config.tls(), TlsMode::StartTls);
    assert_eq!(config.timeout(), Some(Duration::from_secs(30)));
}

#[test]
fn smtp_config_from_env_defaults_to_implicit_tls_on_port_465() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_PORT", "465"),
    ]))
    .unwrap();

    let MailerConfig::Smtp(config) = config else {
        panic!("expected smtp config");
    };
    assert_eq!(config.port(), 465);
    assert_eq!(config.tls(), TlsMode::Tls);
}

#[test]
fn smtp_config_from_env_defaults_to_starttls_on_port_587() {
    for pairs in [
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PORT", "587"),
        ][..],
    ] {
        let config = MailerConfig::from_env_with(env(pairs)).unwrap();

        let MailerConfig::Smtp(config) = config else {
            panic!("expected smtp config");
        };
        assert_eq!(config.port(), 587);
        assert_eq!(config.tls(), TlsMode::StartTls);
    }
}

#[test]
fn smtp_config_from_env_respects_explicit_tls_override_on_port_465() {
    for (tls_value, expected) in [("none", TlsMode::None), ("starttls", TlsMode::StartTls)] {
        let config = MailerConfig::from_env_with(env(&[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PORT", "465"),
            ("SMTP_TLS", tls_value),
        ]))
        .unwrap();

        let MailerConfig::Smtp(config) = config else {
            panic!("expected smtp config");
        };
        assert_eq!(config.port(), 465);
        assert_eq!(config.tls(), expected);
    }
}

#[test]
fn smtp_config_from_env_maps_required_tls_per_port() {
    for (port, tls_value, expected) in [
        ("465", "required", TlsMode::Tls),
        ("465", "true", TlsMode::Tls),
        ("587", "required", TlsMode::StartTls),
        ("587", "true", TlsMode::StartTls),
    ] {
        let config = MailerConfig::from_env_with(env(&[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PORT", port),
            ("SMTP_TLS", tls_value),
        ]))
        .unwrap();

        let MailerConfig::Smtp(config) = config else {
            panic!("expected smtp config");
        };
        assert_eq!(config.tls(), expected);
    }
}

#[test]
fn smtp_config_from_env_rejects_username_without_password() {
    for pairs in [
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USERNAME", "alice"),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USERNAME", ""),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USERNAME", "alice"),
            ("SMTP_PASSWORD", ""),
        ][..],
    ] {
        let error = MailerConfig::from_env_with(env(pairs)).unwrap_err();

        assert!(matches!(error, MailError::Configuration(_)));
        let message = error.to_string();
        assert!(message.contains("SMTP_USERNAME"), "{message}");
        assert!(message.contains("SMTP_PASSWORD"), "{message}");
        assert!(!message.contains("alice"), "{message}");
    }
}

#[test]
fn smtp_config_from_env_rejects_password_without_username() {
    for pairs in [
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PASSWORD", "fake-smtp-secret"),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PASSWORD", ""),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USERNAME", ""),
            ("SMTP_PASSWORD", "fake-smtp-secret"),
        ][..],
    ] {
        let error = MailerConfig::from_env_with(env(pairs)).unwrap_err();

        assert!(matches!(error, MailError::Configuration(_)));
        let message = error.to_string();
        assert!(message.contains("SMTP_USERNAME"), "{message}");
        assert!(message.contains("SMTP_PASSWORD"), "{message}");
        assert!(!message.contains("fake-smtp-secret"), "{message}");
    }
}

#[test]
fn smtp_config_from_env_rejects_both_blank_credentials() {
    let error = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_USERNAME", ""),
        ("SMTP_PASSWORD", ""),
    ]))
    .unwrap_err();

    assert!(matches!(error, MailError::Configuration(_)));
    let message = error.to_string();
    assert!(message.contains("SMTP_USERNAME"), "{message}");
    assert!(message.contains("SMTP_PASSWORD"), "{message}");
}

#[test]
fn smtp_config_from_env_accepts_complete_credentials_and_redacts_password() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_PORT", "465"),
        ("SMTP_USERNAME", "alice"),
        ("SMTP_PASSWORD", "fake-smtp-secret"),
    ]))
    .unwrap();

    let debug = format!("{config:?}");
    assert!(debug.contains("[REDACTED]"), "{debug}");
    assert!(!debug.contains("fake-smtp-secret"), "{debug}");

    let mailer = config.into_mailer().unwrap();
    assert_eq!(mailer.provider_name(), "smtp");
}

#[test]
fn email_client_from_env_with_is_testable_without_process_env_mutation() {
    let client = EmailClient::from_env_with(env(&[
        ("EMAIL_PROVIDER", "local"),
        ("EMAIL_FROM", "noreply@example.com"),
    ]))
    .unwrap();

    assert_eq!(client.mailer().provider_name(), "local");
}

#[test]
fn local_mailer_config_builds_local_provider() {
    let mailer = MailerConfig::Local.into_mailer().unwrap();
    assert_eq!(mailer.provider_name(), "local");
}
