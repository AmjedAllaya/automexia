Fixed

- The GitHub settings audit now explains how to fix a certificate verification failure (a Python without root certificates, or a proxy that re-signs HTTPS traffic) by naming the `SSL_CERT_FILE` setting, instead of ending with a raw TLS error. Certificate checking stays on and the audit offers no way to switch it off.

Changed

- The audit results in `docs/CI-ASSURANCE.md` now record the owner's administrator run: secret scanning, push protection and private vulnerability reporting are enabled, and the Actions policy, default token, contributor approval, secret and variable names, environments and collaborators were read and match the contract.
