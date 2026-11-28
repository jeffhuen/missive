# JMAP testing with Stalwart

Follow this guide to run a local [Stalwart](https://stalw.art/) JMAP server in Docker for smoke testing Missive's `jmap` provider.

## Development scope

> **Development use only.** This Docker setup is for local smoke testing of the JMAP adapter:
>
> - Do not use it for QA or production deployments.
> - It uses `lvh.me`, a public domain that resolves to `127.0.0.1`, as a local DNS convenience rather than a hardened network configuration.
> - It disables sender verification (`must-match-sender = false`).
> - It omits TLS, DKIM, SPF, and DMARC.
>
> For production deployments, follow the [Stalwart documentation](https://stalw.art/docs/) with your own DNS records, TLS certificates, and authentication policies.

## Start a local Stalwart server

```bash
# 1. Start Stalwart
docker run -d --name stalwart-test -p 8080:8080 -p 25:25 -p 587:587 \
  -v /tmp/stalwart-data:/opt/stalwart \
  stalwartlabs/stalwart:latest

# 2. Read the generated admin password
docker logs stalwart-test 2>&1 | grep password
# Output: Your administrator account is 'admin' with password 'XXXXXX'

# 3. Configure hostname and sender matching
docker exec stalwart-test sh -c 'cat >> /opt/stalwart/etc/config.toml << EOF

[server]
hostname = "lvh.me"

[session.auth]
must-match-sender = false
EOF'

# 4. Restart Stalwart to apply the configuration
docker restart stalwart-test

# 5. Create a test domain and user (replace ADMIN_PASS with the password from step 2)
curl -u admin:ADMIN_PASS -X POST -H "Content-Type: application/json" \
  http://localhost:8080/api/principal \
  -d '{"type": "domain", "name": "lvh.me", "description": "Test domain"}'

curl -u admin:ADMIN_PASS -X POST -H "Content-Type: application/json" \
  http://localhost:8080/api/principal \
  -d '{"type": "individual", "name": "demo", "secrets": ["demopass"], "emails": ["demo@lvh.me"], "roles": ["user"]}'

# 6. Run the JMAP example
cargo run --example jmap_integration --features jmap
```

## Why this guide uses `lvh.me`

Stalwart checks that recipient domains resolve in DNS, so non-existent TLDs such as `test.local` fail submission. `lvh.me` resolves to `127.0.0.1` without editing `/etc/hosts` or running a local DNS server.

Because `lvh.me` is an external domain, environments that require offline or deterministic resolution should run a local DNS resolver or use a domain you control.

## Required configuration settings

```toml
[server]
hostname = "lvh.me"

[session.auth]
must-match-sender = false
```

- **`server.hostname`.** Stalwart returns this hostname in the JMAP session response as `apiUrl`. Without it, Stalwart returns the Docker container's internal hostname, which the host cannot reach.
- **`session.auth.must-match-sender`.** When `true` (the default), Stalwart requires the `From` address to match the authenticated user's email address. Setting `false` lets tests send from arbitrary addresses.

### Identity creation

JMAP email submission requires an `identityId` per RFC 8621. Stalwart creates identities automatically after you restart the container with the configuration above, configure an email address on the user, and call `Identity/get`.

## JMAP submission flow

Missive follows the five-step RFC 8621 submission flow, caching the session, identity ID, and drafts mailbox ID across sends:

1. **Session discovery.** Fetch account metadata from `/.well-known/jmap` or `/jmap/session`.
2. **Fetch mailboxes.** Call `Mailbox/get` to locate the drafts mailbox.
3. **Fetch identity.** Call `Identity/get` to obtain the sender identity.
4. **Create draft.** Call `Email/set` with `mailboxIds` pointing to the drafts mailbox.
5. **Submit.** Call `EmailSubmission/set` with `emailId`, `identityId`, and `onSuccessDestroyEmail` so the draft is deleted after delivery.

## Troubleshooting

### "Invalid e-mail address"

- Confirm that the domain resolves in DNS (use `lvh.me` instead of `test.local`).
- Confirm that the user's email belongs to the created domain.

### Empty `Identity/get` response

- Restart Stalwart after modifying `config.toml`.
- Verify that `must-match-sender = false` is set.
- Confirm that the user has `email-send` permission.

### "noRecipients" error

- Confirm that every recipient domain resolves in DNS.
- Use `lvh.me` for local testing.

### `apiUrl` points to the container hostname

- Set `server.hostname = "lvh.me"` in `config.toml`.
- Restart Stalwart.

## Manual `curl` requests

Test the JMAP endpoints directly with `curl`:

```bash
# Get session
curl -s -u demo:demopass http://localhost:8080/jmap/session | jq '{apiUrl, accounts}'

# Get identities
curl -s -u demo:demopass -H "Content-Type: application/json" \
  http://localhost:8080/jmap/ -d '{
  "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:submission"],
  "methodCalls": [["Identity/get", {"accountId": "YOUR_ACCOUNT_ID"}, "i0"]]
}'

# Get mailboxes
curl -s -u demo:demopass -H "Content-Type: application/json" \
  http://localhost:8080/jmap/ -d '{
  "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"],
  "methodCalls": [["Mailbox/get", {"accountId": "YOUR_ACCOUNT_ID"}, "m0"]]
}'

# Send an email (replace placeholder IDs with values from the responses above)
curl -s -u demo:demopass -H "Content-Type: application/json" \
  http://localhost:8080/jmap/ -d '{
  "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail", "urn:ietf:params:jmap:submission"],
  "methodCalls": [
    ["Email/set", {
      "accountId": "YOUR_ACCOUNT_ID",
      "create": {
        "draft": {
          "mailboxIds": {"DRAFTS_MAILBOX_ID": true},
          "from": [{"email": "demo@lvh.me"}],
          "to": [{"email": "demo@lvh.me"}],
          "subject": "Test",
          "bodyValues": {"text": {"value": "Hello!"}},
          "textBody": [{"partId": "text", "type": "text/plain"}]
        }
      }
    }, "e0"],
    ["EmailSubmission/set", {
      "accountId": "YOUR_ACCOUNT_ID",
      "create": {
        "sub": {
          "emailId": "#draft",
          "identityId": "IDENTITY_ID"
        }
      },
      "onSuccessDestroyEmail": ["#sub"]
    }, "s0"]
  ]
}'
```

## Stop and clean up

```bash
docker stop stalwart-test && docker rm stalwart-test
rm -rf /tmp/stalwart-data
```

## References

- [JMAP Mail specification (RFC 8621)](https://www.rfc-editor.org/rfc/rfc8621)
- [Stalwart documentation](https://stalw.art/docs/)
- [lvh.me local domain](http://lvh.me)
