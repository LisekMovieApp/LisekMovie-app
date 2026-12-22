# Security Policy

## Reporting a vulnerability

Please report security vulnerabilities **privately** through
[GitHub Security Advisories](https://docs.github.com/en/code-security/security-advisories/guidance-on-reporting-and-writing-information-about-vulnerabilities/privately-reporting-a-security-vulnerability)
("Report a vulnerability" in the repository's **Security** tab).

Do **not** open public issues, discussions or pull requests that contain
vulnerability details. We will respond in the advisory and coordinate a fix
and disclosure with you.

Please say which version you use (Admin → Dashboard → Server, or
`GET /api/client/hello`), how it is installed, and how to repeat the problem.
Never send passwords, tokens, `.env` files or database dumps.

## Supported versions

Fixes go into the newest version. There are no long-term branches.

## What counts

The server and the web app in this repository, their installers and Docker
files. What they protect against, and what they do not, is written down in
[docs/MODEL_ZAGROZEN.md](docs/MODEL_ZAGROZEN.md) (Polish).
