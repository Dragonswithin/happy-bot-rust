# Mail TLS test certificate

A self-signed P-256 server certificate (not a CA, which rustls refuses as an
end entity) and key for `localhost`, valid for 100 years.
`crates/daemon/src/session/pim/wire.rs` unit tests trust it explicitly to
exercise implicit TLS, STARTTLS and refusal of untrusted servers. It is test
data only and is never trusted by a running daemon.

Regenerate with:

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 36500 \
  -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost" \
  -addext "basicConstraints=critical,CA:FALSE" -addext "extendedKeyUsage=serverAuth" \
  -addext "keyUsage=critical,digitalSignature" \
  -keyout localhost.key -out localhost.crt
```
