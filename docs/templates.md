# Templates

Missive integrates with [Askama](https://github.com/djc/askama) for compile-time checked email templates.

## Setup

Enable the `templates` feature and add `askama` `0.16` with default features disabled:

```toml
[dependencies]
missive = { version = "0.8.0", features = ["resend", "templates"] }
askama = { version = "0.16", default-features = false, features = ["std", "derive"] }
```

Disabling Askama's default features skips its optional `config` feature, which pulls in the unmaintained `basic-toml` crate (`RUSTSEC-2026-0374`). Add `"urlencode"` to Askama's feature list if your templates use the `urlencode` filter.

## Basic usage

Use templates with Missive in two ways:

1. Implement the `EmailTemplate` trait to define subject and recipients on the template struct.
2. Render the template manually and pass the HTML or text body to `Email`.

### Use the `EmailTemplate` trait

The `EmailTemplate` trait keeps the template data, subject, and recipients on one struct:

```html
<!-- templates/welcome.html -->
<!DOCTYPE html>
<html>
<head>
    <title>Welcome to {{ app_name }}</title>
</head>
<body>
    <h1>Welcome, {{ username }}!</h1>
    <p>Thanks for signing up. Click below to verify your email:</p>
    <a href="{{ verify_url }}">Verify Email</a>
</body>
</html>
```

```rust
use askama::Template;
use missive::{Address, EmailTemplate};

#[derive(Template)]
#[template(path = "welcome.html")]
struct WelcomeEmail {
    app_name: String,
    username: String,
    verify_url: String,
    recipient: String,
}

impl EmailTemplate for WelcomeEmail {
    fn subject(&self) -> String {
        format!("Welcome to {}!", self.app_name)
    }

    fn to(&self) -> Address {
        Address::new(&self.recipient)
    }
}
```

Convert the template to an `Email` and send it:

```rust
let template = WelcomeEmail {
    app_name: "My App".to_string(),
    username: "Alice".to_string(),
    verify_url: "https://example.com/verify?token=abc123".to_string(),
    recipient: "alice@example.com".to_string(),
};

let email = template.into_email()?;
client.deliver(email).await?;
```

### Render templates manually

To build the `Email` yourself, call `render()` on the Askama template:

```rust
use askama::Template;
use missive::Email;

#[derive(Template)]
#[template(path = "welcome.html")]
struct WelcomeTemplate {
    app_name: String,
    username: String,
    verify_url: String,
}

let template = WelcomeTemplate {
    app_name: "My App".to_string(),
    username: "Alice".to_string(),
    verify_url: "https://example.com/verify?token=abc123".to_string(),
};

let html = template.render()?;

let email = Email::new()
    .to("alice@example.com")
    .subject("Welcome to My App!")
    .html_body(&html);

client.deliver(email).await?;
```

## Configure `EmailTemplate` options

Override optional methods on `EmailTemplate` to set sender, reply-to, CC, or BCC addresses:

```rust
use missive::{Address, EmailTemplate};

impl EmailTemplate for WelcomeEmail {
    fn subject(&self) -> String {
        "Welcome!".to_string()
    }

    fn to(&self) -> Address {
        Address::new(&self.recipient)
    }

    fn from(&self) -> Option<Address> {
        Some(Address::with_name("My App", "hello@myapp.com"))
    }

    fn reply_to(&self) -> Option<Address> {
        Some(Address::new("support@myapp.com"))
    }

    fn cc(&self) -> Vec<Address> {
        vec![Address::new("team@myapp.com")]
    }

    fn bcc(&self) -> Vec<Address> {
        vec![]
    }
}
```

## Send both HTML and plain text

Include both HTML and plain text bodies to improve deliverability.

### Use `EmailTemplateExt`

Call `into_email_with_text()` from `EmailTemplateExt` to attach a rendered text body:

```rust
use askama::Template;
use missive::{Address, EmailTemplate, EmailTemplateExt};

#[derive(Template)]
#[template(path = "welcome.html")]
struct WelcomeEmail {
    username: String,
    verify_url: String,
    recipient: String,
}

impl EmailTemplate for WelcomeEmail {
    fn subject(&self) -> String {
        "Welcome!".to_string()
    }

    fn to(&self) -> Address {
        Address::new(&self.recipient)
    }
}

#[derive(Template)]
#[template(path = "welcome.txt")]
struct WelcomeText {
    username: String,
    verify_url: String,
}

let html_template = WelcomeEmail {
    username: "Alice".to_string(),
    verify_url: "https://example.com/verify".to_string(),
    recipient: "alice@example.com".to_string(),
};

let text_template = WelcomeText {
    username: "Alice".to_string(),
    verify_url: "https://example.com/verify".to_string(),
};

let text_body = text_template.render()?;
let email = html_template.into_email_with_text(&text_body)?;
```

### Render both bodies manually

```rust
#[derive(Template)]
#[template(path = "welcome.html")]
struct WelcomeHtml {
    username: String,
    verify_url: String,
}

#[derive(Template)]
#[template(path = "welcome.txt")]
struct WelcomeText {
    username: String,
    verify_url: String,
}

let html = WelcomeHtml { /* ... */ }.render()?;
let text = WelcomeText { /* ... */ }.render()?;

let email = Email::new()
    .to("alice@example.com")
    .subject("Welcome!")
    .html_body(&html)
    .text_body(&text);
```

Example templates:

```html
<!-- templates/welcome.html -->
<h1>Welcome, {{ username }}!</h1>
<a href="{{ verify_url }}">Verify</a>
```

```text
<!-- templates/welcome.txt -->
Welcome, {{ username }}!

Verify: {{ verify_url }}
```

## Set the template directory

By default, Askama reads templates from `templates/` at your crate root:

```
my-app/
├── Cargo.toml
├── src/
│   └── main.rs
└── templates/
    ├── welcome.html
    ├── welcome.txt
    └── password_reset.html
```

To load directories from `askama.toml`, enable Askama's `config` feature (`features = ["std", "derive", "config"]`). Enabling `config` pulls in `basic-toml` (`RUSTSEC-2026-0374`).

```toml
[general]
dirs = ["templates", "emails"]
```

## Inherit template layouts

Use Askama template inheritance to share a common email wrapper:

```html
<!-- templates/base.html -->
<!DOCTYPE html>
<html>
<head>
    <style>
        body { font-family: sans-serif; }
        .container { max-width: 600px; margin: 0 auto; }
        .footer { color: #666; font-size: 12px; }
    </style>
</head>
<body>
    <div class="container">
        {% block content %}{% endblock %}

        <div class="footer">
            <p>© 2026 {{ company_name }}</p>
            <p><a href="{{ unsubscribe_url }}">Unsubscribe</a></p>
        </div>
    </div>
</body>
</html>
```

```html
<!-- templates/welcome.html -->
{% extends "base.html" %}

{% block content %}
<h1>Welcome, {{ username }}!</h1>
<p>Thanks for joining us.</p>
{% endblock %}
```

```rust
#[derive(Template)]
#[template(path = "welcome.html")]
struct WelcomeEmail {
    username: String,
    company_name: String,
    unsubscribe_url: String,
    recipient: String,
}

impl EmailTemplate for WelcomeEmail {
    fn subject(&self) -> String {
        format!("Welcome, {}!", self.username)
    }

    fn to(&self) -> Address {
        Address::new(&self.recipient)
    }
}
```

## Inline CSS styles

Email clients support a small subset of CSS. Write inline `style` attributes in your templates or run a CSS inliner such as `css-inline`:

```rust
use css_inline::inline;

let html = template.render()?;
let inlined = inline(&html)?;

let email = Email::new()
    .to("user@example.com")
    .subject("Welcome!")
    .html_body(inlined);
```

## Render dynamic content

Askama supports loops, conditionals, and filters:

```html
<h1>Your Order #{{ order_id }}</h1>

<table>
    {% for item in items %}
    <tr>
        <td>{{ item.name }}</td>
        <td>{{ item.quantity }}</td>
        <td>${{ item.price|fmt("{:.2}") }}</td>
    </tr>
    {% endfor %}
</table>

<p><strong>Total: ${{ total|fmt("{:.2}") }}</strong></p>

{% if has_discount %}
<p>Discount applied: {{ discount_code }}</p>
{% endif %}
```

## Handle template errors

Match `MailError::TemplateError` when calling `into_email()` to handle rendering failures separately from delivery failures:

```rust
use missive::MailError;

let template = WelcomeEmail { /* ... */ };

match template.into_email() {
    Ok(email) => {
        client.deliver(email).await?;
    }
    Err(MailError::TemplateError(err)) => {
        tracing::error!("Template rendering failed: {err}");
    }
    Err(err) => return Err(err),
}
```

## Test templates

Test rendering and `Email` conversion without sending mail:

```rust
#[test]
fn test_welcome_template() {
    let template = WelcomeEmail {
        username: "Alice".to_string(),
        verify_url: "https://example.com/verify".to_string(),
        recipient: "alice@example.com".to_string(),
    };

    let html = template.render().unwrap();
    assert!(html.contains("Welcome, Alice!"));
    assert!(html.contains("https://example.com/verify"));
}

#[test]
fn test_email_conversion() {
    let template = WelcomeEmail {
        username: "Alice".to_string(),
        verify_url: "https://example.com/verify".to_string(),
        recipient: "alice@example.com".to_string(),
    };

    let email = template.into_email().unwrap();
    assert_eq!(email.subject_line(), "Welcome!");
    assert!(email.html_body_content().unwrap().contains("Alice"));
}
```

## Organize email templates

Group Rust template structs under `src/emails/` and template files under `templates/emails/`:

```
src/
├── emails/
│   ├── mod.rs
│   ├── welcome.rs
│   ├── password_reset.rs
│   └── order_confirmation.rs
└── main.rs

templates/
├── emails/
│   ├── base.html
│   ├── welcome.html
│   ├── welcome.txt
│   ├── password_reset.html
│   └── order_confirmation.html
```

```rust
// src/emails/mod.rs
mod welcome;
mod password_reset;

pub use welcome::send_welcome_email;
pub use password_reset::send_password_reset;
```

```rust
// src/emails/welcome.rs
use askama::Template;
use missive::{Address, EmailClient, EmailTemplate, Mailer};

#[derive(Template)]
#[template(path = "emails/welcome.html")]
struct WelcomeEmail {
    username: String,
    verify_url: String,
    recipient: String,
}

impl EmailTemplate for WelcomeEmail {
    fn subject(&self) -> String {
        "Welcome!".to_string()
    }

    fn to(&self) -> Address {
        Address::new(&self.recipient)
    }
}

pub async fn send_welcome_email<M: Mailer>(
    client: &EmailClient<M>,
    to: &str,
    username: &str,
    verify_url: &str,
) -> Result<(), missive::MailError> {
    let template = WelcomeEmail {
        username: username.to_string(),
        verify_url: verify_url.to_string(),
        recipient: to.to_string(),
    };

    let email = template.into_email()?;
    client.deliver(email).await?;
    Ok(())
}
```
