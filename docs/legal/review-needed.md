# Legal questions for review

This is a list of open questions for the owner to take to a licensed lawyer. It comes from
desk research done on 2026-12-07. It is not legal advice, and items marked **[verify]** rest on
secondary sources only.

The owner is based in Vietnam, so Vietnamese law is assumed first. EU and US law are named where
they may also apply, because the code is public and the apps can be used anywhere.

Laws that changed recently and that the project docs now cite:

- Personal Data Protection Law, Law 91/2025/QH15, in force since 1 Jan 2026.
- Decree 356/2025/ND-CP, in force since 1 Jan 2026. It replaced Decree 13/2023/ND-CP.
- Cybersecurity Law, Law 116/2025/QH15, in force since 1 Jul 2026.
- Intellectual Property Law amendments, Law 131/2025/QH15, in force since 1 Apr 2026.
- AI Law, Law 134/2025/QH15, in force since 1 Mar 2026.
- EU Directive 2024/2853 on product liability, which covers software from 9 Dec 2026.

Risk is a rough guess of the exposure for one person who publishes open-source code.

| # | Topic | Risk |
|---|-------|------|
| 1 | Vendor terms and the private EZVIZ API | High |
| 2 | Reverse engineering and technical protection | High |
| 3 | Access to vendor servers as an unofficial client | Medium |
| 4 | Third-party licences | Low to medium |
| 5 | Trademarks and vendor names | Low to medium |
| 6 | Users' privacy duties and the project's exposure | Low for the project |
| 7 | Sound recording and two-way talk | Medium |
| 8 | Hosting user data for sync (ADR-0051, P2) | High once hosted |
| 9 | Cross-border transfer and data localisation | High once hosted |
| 10 | GDPR if hosted sync is offered abroad | Medium to high once hosted |
| 11 | App stores and sideloading | Medium |
| 12 | Cryptography rules | Low today |
| 13 | AI agents, AI law and product liability | Low to medium |
| 14 | Owner status: employment, entity, donations | Medium |
| 15 | What the research notes disclose | Low to medium |

## 1. Vendor terms and the private EZVIZ API

- **Question:** Do the EZVIZ app and cloud terms, or the EZVIZ Studio licence, forbid reverse
  engineering, third-party clients or automated access? What can the vendor do about a public
  repository?
- **Why:** ADR-0044 already names this as the open question. Likely outcomes are account
  suspension, a takedown request to GitHub, or a contract claim against the owner.
- **Note:** Imou is lower risk, because Peeper uses the official Imou Open Platform. That
  platform still has its own developer terms (limits and quotas).
- **Ask:** Read the actual EZVIZ and Imou terms. Is a contract claim possible against someone
  who shares code but no vendor binaries? Does the interoperability purpose help?

## 2. Reverse engineering and technical protection

- **Question:** May the owner analyse the vendor DLLs and publish the research notes
  (`docs/recon/`) and a re-implemented protocol? Does decrypting streams with the camera's own
  verification code count as getting around a technical protection measure?
- **Why:**
  - Vietnam: the IP Law treats deliberate circumvention of effective technical measures as
    infringement (Art. 28; the clause number after the 2022 and 2025 amendments is
    **[verify]**). No interoperability or decompilation exception was found in Law
    131/2025/QH15.
  - US: 17 U.S.C. 1201(f) allows circumvention for interoperability, with limits on sharing the
    means.
  - EU: Directive 2009/24/EC art. 6 allows decompilation for interoperability under
    conditions. Directive 2016/943 art. 3(1)(b) treats reverse engineering of a lawfully
    acquired product as lawful.
- **Ask:** Does any Vietnamese exception cover interoperability? Should `docs/recon/` be cut down
  to what the code needs? Is the permission note in ADR-0044, written while the repository was
  private, safe to keep public?

## 3. Access to vendor servers as an unofficial client

- **Question:** If the EZVIZ bridge presents itself like the official client (app ids, user
  agent, feature codes), is that unauthorised access or misleading, even with the user's own
  account?
- **Why:** Computer misuse laws turn on authorisation: the Vietnamese Penal Code (art. 289,
  **[verify]**), and the US CFAA for US users.
- **Ask:** Do the user's own credentials make the access authorised? Do captcha, two-factor
  sign-in or region locks change that? Should the bridge identify itself as Peeper?

## 4. Third-party licences

- **Question:** Is [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) complete and correct for
  the shipped MSI and phone apps?
- **Open points:**
  - `pyezvizapi` (Apache-2.0): the notices say Peeper contains none of its code and only uses
    knowledge of the API. Some project notes call `helpers/ezviz-cas` a "port" of it. If code
    was ported, Apache-2.0 section 4 needs the licence text, the NOTICE and change notes. The
    owner should confirm which is true.
  - `imouapi` (MIT): the same question, if any code was adapted.
  - The `retina` fork, the YOLOX-nano model, FFmpeg (LGPL, must stay replaceable), UniFFI
    (MPL-2.0, file-level copyleft), the Blender films (CC BY 3.0) and the Contributor Covenant
    (CC BY 4.0).
- **Ask:** A licence audit of the MSI and the APK. Does `MIT OR Apache-2.0` stay valid with
  every dependency?

## 5. Trademarks and vendor names

- **Question:** May the README, the UI, release notes and repository topics name EZVIZ,
  Hikvision, Imou, Dahua and ONVIF? Is "replaces EZVIZ Studio" a problem? May the project say
  "ONVIF" without a conformance test?
- **Why:** Naming a product to say "works with X" is generally allowed in the EU and US. A
  Vietnamese rule to the same effect was not confirmed.
- **Ask:** Confirm for Vietnam. The current practice is plain text names only, no vendor logos,
  icons or look.

## 6. Users' privacy duties and the project's exposure

- **Question:** Can the project be blamed when users misuse a tool that records video and sound?
  Is [DISCLAIMER.md](../../DISCLAIMER.md) enough?
- **Why:** The PDPL has rules on recording in public places (Art. 32 in the English text read).
  The Civil Code protects image and privacy. In the EU, see GDPR Art. 2(2)(c), CJEU case
  C-212/13 and EDPB Guidelines 3/2019.
- **Ask:** Do the PDPL and Decree 356 exclude purely personal use? Does a software publisher
  owe anything beyond the disclaimer?

## 7. Sound recording and two-way talk

- **Question:** Should the app warn when it records sound or when push-to-talk is used? Should
  sound recording be off by default?
- **Why:** Sound is regulated more strictly than video in many places. Some US states need every
  party's consent (see also 18 U.S.C. 2511). Vietnam protects the secrecy of correspondence.
- **Ask:** Is one sentence in the disclaimer enough, or is a one-time notice in the app needed?

## 8. Hosting user data for sync (ADR-0051, P2)

- **Question:** If the project hosts accounts and sync, does the owner become a controller or
  processor under the PDPL, and what is owed to users?
- **Why:** Even with end-to-end encryption, the server would hold e-mail addresses, record ids,
  device ids and timing. Sources mention impact assessments, a 72-hour breach notice, data
  protection officer rules, a grace period for small enterprises, and fines under Decree
  330/2026/ND-CP (all **[verify]**). This does not apply to P0 and P1 (sync through the user's
  own folder), where the project receives nothing.
- **Ask:** Which filings and policies are needed? Does one person need a company before hosting
  data for others? Is encrypted data still personal data for the host?

## 9. Cross-border transfer and data localisation

- **Question:** Is a sync server outside Vietnam a cross-border transfer that needs a transfer
  impact dossier? Does the Cybersecurity Law's data localisation apply?
- **Why:** Decree 356 Art. 18 requires a dossier. Sources disagree on whether it must be
  reviewed before the transfer or filed within 60 days, and on a later amendment by Decree
  392/2026/ND-CP (**[verify]**). Law 116/2025/QH15 and Decree 333/2026/ND-CP keep data
  localisation duties (**[verify]**).
- **Ask:** The current text of these articles. Whether a host in Singapore or the US needs a
  dossier. Whether hosting inside Vietnam is simpler.

## 10. GDPR if hosted sync is offered abroad

- **Question:** Would the project need an EU representative (GDPR art. 27), a privacy notice, a
  processing agreement with the host and a transfer mechanism?
- **Ask:** Is "not offered in the EU" enough, or should P2 be limited to a backend the user runs
  themselves?

## 11. App stores and sideloading

- **Question:** Can the Android and iOS apps be published beyond personal sideloading? Would the
  unofficial EZVIZ path pass store review?
- **Why:** Android developer verification began on 30 Sep 2026 in four countries and is planned
  worldwide in 2027. Apple sideloading with a free account needs re-signing every 7 days. Store
  review checks private API use and privacy rules.
- **Ask:** Review the Google Play and Apple developer terms before any submission. ADR-0044
  already requires owner approval after a legal review.

## 12. Cryptography rules

- **Question:** Does shipping `argon2`, `chacha20poly1305` and TLS trigger licence or notice
  duties?
- **Why:** In Vietnam, civil cryptography products are a licensed activity under Law
  116/2025/QH15 and Decree 341/2026/ND-CP (start date **[verify]**). US export rules largely
  exclude public encryption source code, sometimes with a notice step (**[verify]**). The EU has
  dual-use Regulation 2021/821.
- **Ask:** Does the Vietnamese regime reach one person who publishes source code? Should the
  repository carry a short export note?

## 13. AI agents, AI law and product liability

- **Question:** Who is liable if an AI agent that controls Peeper through MCP causes harm or
  exposes data? Do AI or product liability rules apply to a free tool?
- **Why:**
  - Vietnam's AI Law 134/2025/QH15 sets duties by risk level (Decree 142/2026/ND-CP and Decision
    33/2026/QD-TTg). Whether local person and vehicle detection or an MCP interface falls in a
    tier was not checked.
  - EU Directive 2024/2853 excludes free and open-source software supplied outside a commercial
    activity. Donations, paid hosting or paid support could count as commercial.
  - The EU Cyber Resilience Act (Regulation 2024/2847) largely excludes non-commercial open
    source; the reporting start date is **[verify]**.
  - The liability limits in the disclaimer may not hold for personal injury or gross
    negligence.
- **Ask:** Should the project stay clearly non-commercial? Peeper has no face recognition or
  other biometric identification; adding it would change this analysis a lot. Is "off by
  default plus warnings" enough for MCP?

## 14. Owner status: employment, entity, donations

- **Question:** Does the owner's employment contract give the employer rights over this side
  project? Should a company or foundation hold the repository, the name and any hosted service?
  What follows from donations?
- **Ask:** Review the employment agreement. Advise on an entity before hosting for others.

## 15. What the research notes disclose

- **Question:** Do `docs/recon/` and the code disclose weaknesses in vendor products? Is there
  any duty or risk in publishing them?
- **Ask:** A short coordinated disclosure policy toward vendors, and whether some details should
  be removed.

## Not legal questions, but related owner decisions

- Turn on private vulnerability reporting and code scanning in the GitHub settings
  ([ADR-0055](../adr/0055-governance-gates.md)).
- Choose a conduct report channel. [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md) uses the
  private security report form for now. If a report is about the owner, a second person should
  handle it.
- Decide whether the in-app About screen links to these policies. Today it shows the credits,
  the licence and the third-party notices, but not PRIVACY.md or DISCLAIMER.md. Adding links is a
  code change with a test.
