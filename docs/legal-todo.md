# Legal to-do for server-held data (parked)

Date: 2026-12-14
Status: **Parked.** The owner decided that server-side user data (Easy/Strict sync) is for
the owner's personal use only for now. `PRIVACY.md` and the legal documents are not being
updated yet. Work stops at plan and docs.

**Trigger: do this BEFORE server-held data is opened to any user other than the owner**
(public sign-up, a second tester, a release that ships sync on).

This is research, not legal advice. It exists so nobody redoes the research. A licensed
lawyer must confirm the open points below.

## What is verified

Scope of the research: Vietnam first, EU GDPR second. US not assessed.

| Fact | Status | Note |
|---|---|---|
| Decree 356/2025/ND-CP is dated 31/12/2025, effective 01/01/2026 (Art 42.1) | Verified | Read from the signed PDF on the government portal. The official legal database blocked automated access (HTTP 403). |
| Decree 356 replaces Decree 13/2023/ND-CP (Art 42.2) | Verified | Same PDF. |
| Art 17.1: storing data on a foreign provider's cloud, or processing Vietnam-collected data on a platform abroad, is a cross-border transfer | Verified | Same PDF. That the current hosting region triggers it is our reading, not a stated finding. |
| Art 18: dossier = report Mau 09 + contract with the recipient + the sender's data-protection policies | Verified | Same PDF. |
| Art 18: dossier goes to the Ministry of Public Security agency with notice Mau 01a (organisation) or 01b (individual), within 60 days of the first transfer | Verified | Same PDF. The agency answers in 15 days and may ask for completion within 30 days. |
| Art 20: dossier is updated every 6 months, or within 10 days after listed changes | Verified | Same PDF. |
| Art 41: small and micro businesses are exempt only from Law Art 21, 22 and 33.2, not from Law Art 20 (transfer) | Verified | Decree text. An exemption from the transfer dossier is NOT FOUND in the Decree. No exemption for individuals found either. |
| Art 17.3: five exemptions from the transfer dossier (press, public data, emergency, HR, contract/payment/travel) | Verified (text) | They refer to Law Art 20.6 a/b/c, which was not read. None fits Peeper in our reading. |
| Art 5: reply within 2 working days; stop processing or withdraw within 15 days; delete within 20 days; 20 and 30 days if a processor must act; one extension | Verified | Same PDF. |
| Art 6: consent must be verifiable (who, when, what); the controller must store it and carries the burden of proof; no default-consent settings | Verified | Same PDF. |
| Art 29: breach records kept at least 5 years; breach notice within 72 hours | Verified | Same PDF. Only applies after an incident. |
| The Decree sets no general retention period | Verified absent | Read pages 1-38 for this. Fixed retention periods are NOT FOUND. |
| Law 91/2025/QH15 adopted 2025-06-26, effective 2026-01-01 | Verified | Record in the Ministry of Public Security legal database. The Law text itself was not read. |
| Law 91 Art 9: consent must be voluntary, explicit, specific; silence is not consent | Secondary | English translation and database summary. |
| Law 91 Art 14: delete when the purpose ends or the legal period ends | Secondary | Translation only. |
| Law 91 article numbers in general (4, 9, 14, 20, 38) | Secondary | The Decree's own cross-references to Law Art 20.1, 21, 22, 33.2 and 38 are verified. The rest come from a translation. |
| Whether the 60-day clock is already running | Unverified | We do not know the date any non-owner data first reached the server. |
| Hosting plan and real backup window of the sync provider | Unverified | The 7-day window is a third-party figure for the Pro plan. The project's actual plan was not checked. |
| Hosting region | Open | `PRIVACY.md` says Tokyo. The lawyer memo listed the region as unconfirmed. Check before filing. |
| Cybersecurity Law 116/2025 (data localisation) | Unverified | Not read. Lawyer question 5. |
| GDPR Art 3(2) applies, and an EU representative (Art 27) is needed | Unverified | Lawyer question 8. |
| Penalties and fines | Unverified | Not researched. Lawyer question 2. |

Contradictions in the sources:

- The final report says Decree 356 was read page by page (71 pages). The primary-source
  notes say the forms (pages 39-71) were mostly not read. Only the body (pages 1-38) is
  solid. Mau 09 was read only to its first page.
- An early researcher note called Decree 356 "secondary source only". The later primary
  read supersedes it.
- The final report cites "Law 91 Art 14" for retention. That comes from a translation.

## PRIVACY.md fixes

The report lists 8 items beyond the two open placeholders (retention, safeguards).
Section names are used instead of line numbers because lines move.

1. **Consent record on the server.** The record of the Easy/Strict choice lives only on the
   user's PC. The controller must store consent and prove it. Needs code. Decree Art 6.2.
2. **"Choosing a mode" is not clearly valid consent.** Make the choice explicit and
   specific, with no preselection. For EU users, consider contract instead of consent.
   Law Art 9; Decree Art 6.3. Wording only.
3. **Withdrawing consent.** "Sign out" is not withdrawal. The only channel is a private
   security advisory, which is hard to use. Needs a real withdrawal path. Decree Art 5.2
   (2 working days to reply, 15 days to act). Needs code and a mailbox.
4. **Privacy contact and delete button.** Add a private mailbox and a delete-account
   button in the app. Decree Art 5.1 (clear procedures for rights) and Art 5.4 (deletion).
   Needs code and a mailbox.
5. **Missing rights.** Add restrict, object, take your data with you, and complain to the
   Ministry of Public Security. Decree Art 5. The sources do not give the Law article for
   the complaint right. Wording only.
6. **Google is an independent controller,** not the operator's processor. No article cited
   in the sources. Wording only.
7. **Provider onward transfers.** The sync provider also moves data to Singapore and the US;
   the page names only Tokyo. Decree Art 17.1; Art 18.3 (recipient's onward transfers go in
   the dossier). Wording only.
8. **Age line and old accounts.** Add a 16+ line. Accounts made before the consent record
   exists have no record, so ask whether they need re-consent (accounts made Easy since
   0.5.50). No article cited in the sources for the 16+ age. Wording only.

The report's suggested split: items 2, 5, 6, 7, 8 are wording only. Items 1, 3, 4 need code.

Retention wording proposed in the report (not applied; the 7 is unverified):

- Account: deleted within 20 days of a request, or after 12 months without sign-in, with an
  email 30 days before.
- Easy recovery code: deleted when the user moves to Strict and when the account is deleted.
- Backups: drop out of the provider's backups within [7] days.
- Deletion log: kept 12 months (request date, completion date).

## Questions for a licensed lawyer

The report lists 11.

1. Must an individual with no business registration file Mau 09 and 01b? Is the 60-day
   clock already running?
2. For a free service with no revenue, which penalty band applies?
3. Do Law Art 21, 22 and 33.2 apply to an individual operator?
4. Is a user's own cloud sync a "data subject transferring their own data" (Law Art 20.6.c)?
5. Does Cybersecurity Law 116/2025 require data to stay in Vietnam?
6. Does the Law apply to foreign users' data processed by a Vietnamese individual?
7. Is "choose Easy or Strict" valid consent under Art 9, or is a separate consent screen
   needed?
8. Does GDPR apply under Art 3(2)? Is an EU representative (Art 27) needed? Are standard
   contractual clauses with the provider's US entity enough?
9. Can the 12-month inactivity rule and the 12-month deletion log be defended?
10. Is a private security advisory an acceptable privacy channel? What reply time applies
    when the operator is away?
11. How to handle a legal order demanding Easy-mode data (the operator can read it)?

Earlier lawyer-memo points not in the 11: are camera IPs or home location sensitive data
under Decree 356; and can Easy rest on contract if it is opt-in.

## Owner decisions still open

None is needed while the service is owner-only. Recommended option first.

1. **Who handles the Mau 09 dossier?**
   - A (recommended): an agent drafts Mau 09, Mau 01b and the provider contract, a lawyer
     reviews, the owner files. Why: the Decree names no exemption for individuals, and a
     draft makes the lawyer's job cheap.
   - B: ask the lawyer first, draft nothing.
   - C: do not file. Legal risk; not recommended.
2. **Retention rule.**
   - A (recommended): delete on request and after 12 months without use. Why: the Law sets
     no general period, so a stated limit is the safer reading of "delete when the purpose
     ends". Needs a server job.
   - B: delete on request only. No code; the lawyer must confirm it is enough.
3. **Apply the PRIVACY.md fixes?**
   - A (recommended): apply the wording-only items (2, 5, 6, 7, 8) in one commit, keep
     facts in brackets. Why: cheap, no code, no new claims.
   - B: wording, plus a code lane for items 1, 3, 4.
   - C: change nothing until the lawyer answers.
4. **Privacy email.**
   - A (recommended): the owner supplies an address and it goes in `PRIVACY.md`. Why: a
     private advisory is hard for a normal user, and a lawyer may not accept it.
   - B: keep the private advisory.

## Code work this would trigger (not started)

- Server-side consent record: choice, time, app version, per account. Not started.
- Delete-account button in the app, wired to a server delete. Not started.
- Inactivity-deletion job: 12 months without sign-in, email 30 days before. Not started.
- Privacy mailbox: an address, a link in the app and in `PRIVACY.md`. Not started.

## Before filing anything

- Confirm the hosting region and the project's real plan and backup window.
- Confirm Law 91 article numbers against the Vietnamese official text.
- Read the Mau 09 pages (Decree appendix) in full.
- Then take the 11 questions to a licensed lawyer.
