# Synthetic PuTTY test keys

Both encrypted keys are public test fixtures from the RustCrypto `ssh-key` crate,
version 0.7.0-rc.11. Their passphrase is `123`. They must only be used in tests.
The v2 and v3 examples originate from `tests/examples/id_rsa_3072_enc.ppk2` and
`tests/examples/id_ed25519_enc.ppk` respectively. The OpenSSH fixture is
`tests/examples/id_ed25519.aes256-ctr.enc`, with passphrase `hunter42`.
See the included MIT license.
