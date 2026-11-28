# Testing

Test email delivery in memory with `LocalMailer` and the assertion helpers in `missive::testing`.

## Setup

Enable the `local` feature in `[dev-dependencies]`:

```toml
[dev-dependencies]
missive = { version = "0.8.0", features = ["local"] }
```

## Basic usage

Create a `LocalMailer`, wrap a clone in `EmailClient`, deliver your emails, and assert against the mailer:

```rust
use missive::{Email, EmailClient};
use missive::providers::LocalMailer;
use missive::testing::*;

#[tokio::test]
async fn test_sends_welcome_email() {
    let mailer = LocalMailer::new();
    let client = EmailClient::new(mailer.clone())
        .with_default_from("noreply@example.com");

    let email = Email::new()
        .to("user@example.com")
        .subject("Welcome!")
        .text_body("Thanks for signing up.");

    client.deliver(email).await.unwrap();

    assert_email_sent(&mailer);
    assert_email_to(&mailer, "user@example.com");
    assert_email_subject(&mailer, "Welcome!");
}
```

## Available assertions

### Positive assertions

| Function | Checks |
|----------|--------|
| `assert_email_sent(&mailer)` | At least one email was sent |
| `assert_email_count(&mailer, n)` | Exactly `n` emails were sent |
| `assert_email_to(&mailer, email)` | An email was sent to this address |
| `assert_email_from(&mailer, email)` | The last email was from this address |
| `assert_email_subject(&mailer, text)` | An email has this exact subject |
| `assert_email_subject_contains(&mailer, text)` | A subject contains this text |
| `assert_email_html_contains(&mailer, text)` | An HTML body contains this text |
| `assert_email_text_contains(&mailer, text)` | A text body contains this text |
| `assert_email_has_attachment(&mailer, filename)` | An email includes an attachment with this filename |
| `assert_email_matches(&mailer, predicate)` | An email matches the predicate |

### Negative assertions

| Function | Checks |
|----------|--------|
| `assert_no_emails_sent(&mailer)` | No emails were sent |
| `refute_email_to(&mailer, email)` | No email was sent to this address |
| `refute_email_subject(&mailer, text)` | No email has this subject |
| `refute_email_matches(&mailer, predicate)` | No email matches the predicate |

### Regex assertions

These functions are included with the `local` feature:

| Function | Checks |
|----------|--------|
| `assert_email_subject_matches(&mailer, regex)` | A subject matches the regex |
| `assert_email_html_matches(&mailer, regex)` | An HTML body matches the regex |
| `assert_email_text_matches(&mailer, regex)` | A text body matches the regex |

## Failure output

When an assertion fails, it prints every captured email to help you diagnose mismatches:

```
Expected an email to be sent to 'wrong@example.com'.

Emails sent:
  1. To: [user@example.com], From: sender@example.com, Subject: "Welcome!"
  2. To: [admin@example.com], From: noreply@example.com, Subject: "Alert"
```

## Check custom predicates

Use `assert_email_matches` when you need to check multiple fields together:

```rust
assert_email_matches(&mailer, |email| {
    email.to_addresses().iter().any(|a| a.email().ends_with("@company.com"))
        && email.subject_line().contains("Invoice")
        && !email.attachments().is_empty()
});
```

## Simulate delivery failures

Call `set_failure` on `LocalMailer` to test error handling, and call `clear_failure` to resume normal capture:

```rust
#[tokio::test]
async fn test_handles_email_failure() {
    let mailer = LocalMailer::new();
    let client = EmailClient::new(mailer.clone())
        .with_default_from("noreply@example.com");

    mailer.set_failure("SMTP connection refused");

    let email = Email::new()
        .to("user@example.com")
        .subject("Test");

    let result = client.deliver(email).await;

    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("connection refused"));

    mailer.clear_failure();
}
```

## Flush emails between phases

Call `flush_emails` to read and clear all stored emails in one step:

```rust
#[tokio::test]
async fn test_multiple_phases() {
    let mailer = LocalMailer::new();

    send_signup_emails(&mailer).await;

    let signup_emails = flush_emails(&mailer);
    assert_eq!(signup_emails.len(), 2);

    assert_no_emails_sent(&mailer);

    send_password_reset(&mailer).await;

    assert_email_count(&mailer, 1);
    assert_email_subject_contains(&mailer, "Password");
}
```

## Inspect captured emails directly

Read stored `Email` values directly from `LocalMailer` when you need custom checks:

```rust
let mailer = LocalMailer::new();

// Deliver emails here.

let emails = mailer.emails();

if let Some(stored) = mailer.last_email() {
    let email = &stored.email;
    println!("To: {:?}", email.to_addresses());
    println!("Subject: {}", email.subject_line());
    println!("HTML: {:?}", email.html_body_content());
    println!("Attachments: {}", email.attachments().len());
}

let welcome_emails = mailer.find_emails(|e| e.subject_line().contains("Welcome"));
```

## Structure test suites

### Use `tokio::test`

```rust
#[tokio::test]
async fn test_email() {
    let mailer = LocalMailer::new();
    // Deliver and assert here.
}
```

### Share a test helper

```rust
fn test_client() -> (EmailClient<LocalMailer>, LocalMailer) {
    let mailer = LocalMailer::new();
    let client = EmailClient::new(mailer.clone())
        .with_default_from("noreply@example.com");
    (client, mailer)
}

#[tokio::test]
async fn test_one() {
    let (client, mailer) = test_client();
    // Deliver through client and assert against mailer.
}
```

### Clear shared mailers between tests

Each `LocalMailer::new()` creates isolated storage. If two tests share one mailer, clear it before assertions:

```rust
mailer.clear();
```

## Testing guidelines

1. **Inject `EmailClient`.** Pass the test client explicitly instead of mutating the global mailer.
2. **Assert specific fields.** Check recipients, subject, and body content rather than only calling `assert_email_sent`.
3. **Test failure paths.** Call `set_failure()` to verify retry and error handling logic.
4. **Flush between phases.** Call `flush_emails()` in multi-step flows so later assertions inspect only new emails.
5. **Check attachments.** Verify attachment names and counts whenever an email sends files.
