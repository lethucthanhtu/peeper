# Disclaimer

This page is not legal advice. Open questions for a lawyer are listed in
[docs/legal/review-needed.md](docs/legal/review-needed.md).

## Not affiliated

Peeper is an unofficial, independent project. It is not made, sponsored, approved or endorsed
by EZVIZ, Hikvision, Imou, Dahua, Lechange or any other camera maker or cloud service.

## Trademarks

EZVIZ, Hikvision, Imou, Dahua, Lechange, ONVIF, Windows, Android, iOS and all other product and
company names are trademarks of their owners. This project names them only to say which
products Peeper works with. Naming them does not mean any link with, or approval by, their
owners.

## How Peeper talks to cameras

Peeper is meant for cameras you own or are allowed to use.

- **LAN cameras:** Peeper uses public standards: ONVIF, RTSP and WS-Discovery.
- **Imou:** Peeper uses the official Imou Open Platform, with an app id and secret that you
  create in your own Imou developer account.
- **EZVIZ:** Peeper uses interfaces that EZVIZ does not document or support. They were found by
  studying how the vendor's software talks to your own devices, so that Peeper can work with
  them (interoperability).

Peeper does not include any vendor software, libraries or keys. Where a vendor library is
needed, Peeper loads the copy that is already installed on your PC.

## Vendor terms

Using a vendor cloud through Peeper may break that vendor's terms of service. The vendor may
change or block these interfaces at any time, so Peeper can stop working without notice. The
vendor may also limit or suspend your account. You are responsible for reading and following the
vendor's terms. If you are not sure, do not add a cloud account to Peeper.

## No warranty

Peeper is provided "as is", without warranty of any kind. The authors are not liable for any
damage, loss or claim that comes from using it. The full terms are in
[LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE); you may use either one. Some
laws do not allow certain limits on liability. Where such a law applies to you, it still
applies.

## Your cameras and the law

You are responsible for using Peeper lawfully. This covers video, pictures, sound and detection
results.

- Get consent where the law requires it.
- Do not point cameras at places where people expect privacy.
- Tell people that you record them, where the law requires it.
- Keep recordings safe, and delete them when you no longer need them.

Laws that may apply to you include, for example, Vietnam's Personal Data Protection Law
(Law 91/2025/QH15) with Decree 356/2025/ND-CP, and the EU General Data Protection Regulation
(GDPR). The GDPR exemption for purely personal use is narrow: a camera that also covers a street
or a neighbour's property may not be covered by it (Court of Justice of the EU, case C-212/13).
Rules on recording sound differ a lot between countries and states; in some places everyone in
a conversation must agree to it.

Peeper keeps recordings and pictures only on your own devices. You decide who can see them. See
[PRIVACY.md](PRIVACY.md).

## AI agents (MCP)

Peeper has a local MCP server, so that AI apps on the same PC can read and control Peeper. It is
off by default. If you turn on control, an AI agent can, for example, change the layout, move
cameras and start recording. AI agents make mistakes, and you are responsible for what they do
with your cameras. Turn it on only for agents you trust, and turn it off when you do not need
it. See [docs/mcp.md](docs/mcp.md).

## Safety

Do not rely on Peeper as your only security or safety system. Cameras, networks, vendor clouds
and software can all fail. Do not use Peeper for medical or life-safety purposes.

## Changes

This page may change. Changes are listed in [CHANGELOG.md](CHANGELOG.md) and are visible in the
git history.
