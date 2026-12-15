# Sync service setup (owner guide)

This guide is for the owner of the Peeper release. After it, you have a Supabase project with
Google sign-in, a release build that signs in, and a checklist that proves it works.

Users do none of this. They click **Sign in with Google** in a build that has the service switched
on. The design and its reasons are in
[ADR-0051](adr/0051-account-and-e2e-sync.md); the request contract is in
[sync-backend.md](sync-backend.md).

The steps below assume a Supabase project of its own for Peeper, which is the preferred setup. If
your organisation is at its free-project limit, you can share a project that already serves another
app; read [Sharing a Supabase project with another app](#sharing-a-supabase-project-with-another-app)
before you start.

Never put a real project URL or key in a file in this repo. This guide uses placeholders:
`<project-ref>` is the short id of your Supabase project, and `<anon-key>` is its public API key.

## What you need

- A Supabase account (the Free plan is enough).
- A Google account that owns a Google Cloud project (a new one is fine).
- Admin rights on the GitHub repository, to set repository variables.
- The Supabase CLI, or the SQL editor in the Supabase dashboard, to apply the schema.

## 1. Create the Supabase project

1. In the Supabase dashboard, click **New project**. Pick an organisation, a name, a strong
   database password and the region closest to most of your users.
2. Wait until the project is ready. Open **Project Settings > General** and note the **Project
   ID**. This is your `<project-ref>`. Your project URL is `https://<project-ref>.supabase.co`.
3. Open **Project Settings > API Keys** and note the public **anon** key (shown as the publishable
   key in newer projects). This is your `<anon-key>`. Do not copy the `service_role` or secret
   key anywhere: Peeper never uses it.

The anon key is public by design. It only names the project, and Row Level Security protects the
data. It is still kept out of the repo and passed in at build time (step 5).

## 2. Apply the schema

The schema is `supabase/migrations/20261208000000_sync_init.sql`. Use one of these:

- **Supabase CLI.** From the repo root, run `supabase link --project-ref <project-ref>` and then
  `supabase db push`.
- **SQL editor.** Open **SQL Editor > New query**, paste the whole file and click **Run**.

You should see no error. Open **Table Editor**: the tables `devices`, `wrapped_keyrings`,
`recovery`, `account_epoch`, `approval_requests` and `records` are there, each marked with Row
Level Security. They live in the schema `peeper`, so pick `peeper` in the schema selector of the
Table Editor. The helper functions live in `peeper_private`. If a run stops with an error, fix the cause and run the file again on an empty
project; the file is meant to be applied once.

## 3. Set up Google sign-in

Peeper signs in with Google only. You make a Google client, then give its id and secret to
Supabase.

### 3.1 The Google consent screen

1. In [Google Cloud Console](https://console.cloud.google.com/), select or create a project.
2. Open **APIs & Services > OAuth consent screen** (shown as **Google Auth Platform** in newer
   consoles). Choose user type **External**.
3. Fill in the app name (for example "Peeper"), a support e-mail and a developer contact e-mail.
4. Under scopes, add only `openid`, `.../auth/userinfo.email` and `.../auth/userinfo.profile`.
   Peeper needs nothing more.
5. While the app is in **Testing**, only the test users you list can sign in. Add yourself and
   anyone who tries the build. To open sign-in to everyone, publish the app; because these scopes
   are not sensitive, Google does not ask for a review.

### 3.2 The Google OAuth client

1. Open **APIs & Services > Credentials > Create credentials > OAuth client ID**.
2. Choose the type **Web application**. Name it "Peeper Supabase".
3. Under **Authorised redirect URIs**, add exactly:

   ```text
   https://<project-ref>.supabase.co/auth/v1/callback
   ```

   Do not add any `127.0.0.1` address here. Google talks to Supabase, and Supabase talks to the
   app.
4. Click **Create** and copy the **Client ID** and **Client secret**.

### 3.3 Turn Google on in Supabase

1. In the Supabase dashboard, open **Authentication > Sign In / Providers** and select
   **Google**.
2. Turn it on, paste the **Client ID** and **Client secret**, and click **Save**.
3. On the same page, make sure the **Email** provider and every other provider are off, and that
   new sign-ups are allowed (Google sign-in creates the account on first use).
4. Open **Authentication > Sign In / Providers > Supabase Auth settings** (or **User Signups**)
   and keep **Allow anonymous sign-ins** turned **off**. Peeper never signs in anonymously, and an
   anonymous user would get a real `auth.uid()` that can write to the sync tables.

## 4. Allow the loopback redirect

The desktop app waits for Google's answer on a local address with a random port
(`http://127.0.0.1:<port>/auth/callback`). Supabase only redirects to addresses on its allow-list.

1. Open **Authentication > URL Configuration**.
2. Under **Redirect URLs**, add:

   ```text
   http://127.0.0.1:*/auth/callback
   ```

3. Leave **Site URL** as it is. Peeper does not use it.

Supabase matches these entries as glob patterns. Confirm in the live check (below) that the
wildcard port is accepted. Only if sign-in stops with a "redirect URL not allowed" message,
replace the entry with the wider fallback `http://127.0.0.1:*/**` and check again. Do not widen it
to a host you do not control.

Android and iOS sign-in is not built yet. When it is, you add their redirect schemes here too.

## 5. Give the release build its two values

A build has sync only if it was compiled with both `PEEPER_SYNC_URL` and `PEEPER_SYNC_ANON_KEY`.
An empty value counts as unset.

The release workflow (`.github/workflows/release.yml`) reads them from GitHub Actions **repository
variables** and passes them to the Windows build. If a variable is missing or invalid, the release
job fails before it builds, so a release never ships without sync. `scripts\installer.ps1` stops
the same way for a local MSI; `-NoSync` skips that check on purpose (CI does).

1. In the GitHub repository, open **Settings > Secrets and variables > Actions > Variables**.
2. Click **New repository variable** and add:

   | Name | Value |
   |------|-------|
   | `PEEPER_SYNC_URL` | `https://<project-ref>.supabase.co` |
   | `PEEPER_SYNC_ANON_KEY` | `<anon-key>` |

3. Use **Variables**, not **Secrets**. The anon key is public, and a variable keeps the value
   visible to you in the workflow settings. A secret would be masked in logs without making the
   shipped binary any safer.

The URL must start with `https://`. The next tagged release is compiled with sync on.

## 6. Set up a development build

A debug build, and only a debug build, also reads the two names from the environment when it
starts, and they override the compiled values. A release build ignores the environment.

```powershell
$env:PEEPER_SYNC_URL = "https://<project-ref>.supabase.co"
$env:PEEPER_SYNC_ANON_KEY = "<anon-key>"
. scripts\env.ps1
& "$env:CARGO_TARGET_DIR\debug\peeper.exe"
```

Use your own values in your own shell. Do not save them in a script or file that you commit. To
compile the values into a local release build instead, set the same two variables before you run
`scripts\package.ps1`. More on the developer side is in
[development.md](development.md#sync-service-optional).

## 7. Live check

Run this after step 5 or 6 on a real PC with a Google test user. Every line should pass.

- [ ] **Settings > Accounts & bridges > Peeper account** shows **Sign in with Google**, not
      only "Local mode" with no sign-in button.
- [ ] Clicking it opens the default browser on a Google page, and the address bar shows a
      `https://<project-ref>.supabase.co/auth/v1/authorize` or Google address.
- [ ] After you choose the account, the browser shows the "you can close this tab" page, with no
      "redirect URL not allowed" error. This proves the loopback allow-list (step 4).
- [ ] Peeper shows **Signed in as** your e-mail address.
- [ ] On the first device, Peeper shows **Your recovery code** once. After **I saved it**, the group
      shows **Syncing…** and then **Up to date** with a "Last synced" line.
- [ ] In the Supabase **Table Editor** (schema `peeper`), `devices`, `wrapped_keyrings` and `account_epoch` each have
      one row for your user, and `recovery` has one row. `records` has one row for each camera
      you have, and one for your preferences. The rows hold only ciphertext.
- [ ] **Sync now** ends in **Up to date**, with no error.
- [ ] Close and start Peeper again. It shows **Signed in as** your e-mail address without asking
      you to sign in.
- [ ] Click **Sign out**. The button changes back to **Sign in with Google**. In Windows
      **Credential Manager > Windows Credentials**, the entry `camdeck-sync/auth/session` is gone.
- [ ] Click **Sign in with Google**, then **Cancel sign-in**. Peeper returns to signed out. If you
      finish the Google page afterwards, the browser cannot reach Peeper and shows a connection
      error; that is correct.
- [ ] Sign in with a second Google account that is not a test user (while the app is in Testing).
      Google refuses it.
- [ ] Row Level Security: in the Supabase SQL editor, run `select count(*) from peeper.devices;`
      as the `anon` role (**Role** selector, or `set role anon;`). It must fail with a permission
      error, not return rows.

### Two PCs

This check proves that cameras move between PCs. You need two PCs with the same build.

- [ ] Sign in with the same Google account on PC A and PC B. On a Strict account, approve PC B
      from PC A (or use the recovery code); an Easy account needs neither. See
      [Keys and devices](user-guide.md#keys-and-devices).
- [ ] On PC A, add a camera with a password.
- [ ] On PC A, click **Sync now**, or wait up to 5 minutes. PC A shows **Up to date**.
- [ ] On PC B, click **Sync now**, or wait up to 5 minutes. The camera appears in the list and
      grid with the same name.
- [ ] With **Sync camera passwords** on (the default), the camera on PC B opens without asking
      for its password. With the switch off on PC A, PC B asks for it; enter it and the picture
      opens.
- [ ] Rename the camera on PC B. Within about 10 seconds PC B starts a round, and the new name
      reaches PC A on its next round.
- [ ] On PC A, change the camera's host or user name. After both PCs have synced, the camera on
      PC B uses the new address. With the switch off, PC B asks for its password again.
- [ ] In the Supabase **Table Editor**, the new rows in `records` show no camera name, host or
      user name.

#### A second device, step by step

Run this before a release, on a second PC or in Windows Sandbox as the second device. Write down
the build, the mode and what failed.

- [ ] **Easy on PC B.** With the account in Easy mode, sign in on PC B. PC B unlocks without
      the recovery code and without an approval from PC A, and the cameras appear after the
      first sync.
- [ ] **Strict on PC B.** Switch the account to Strict on PC A, then sign in on a fresh PC B.
      PC B shows that it waits for approval and a short code. It syncs nothing until you
      approve it from PC A, after checking that PC A shows the same code, or type the recovery
      code.
- [ ] **Windows Sandbox as device 2.** If you have no second PC, install the same MSI in Windows
      Sandbox with networking on and sign in there. The Sandbox is a new device each time it
      starts, so remove it from **Keys and devices** on PC A when you are done. Removing a
      device makes a new recovery code; save it.
- [ ] **Password needed once.** With **Sync camera passwords** off, each camera on the new device
      asks for its password once. After
      you enter it, the camera opens, and it does not ask again after a restart.
- [ ] **Sign out.** On the new device, click **Sign out**. Peeper returns to signed out, and the
      cameras stay in the list.
- [ ] **Remote view on a phone hotspot.** Connect PC B to a phone hotspot instead of the home
      network. Cloud cameras (EZVIZ, Imou) play. LAN cameras play only with Tailscale or a VPN;
      without one they show no picture, as described in
      [Cameras do not play on a second PC](#cameras-do-not-play-on-a-second-pc).
- [ ] **Wi-Fi isolation.** If PC B is on the same router but LAN cameras do not play, check for
      client isolation or a guest SSID before you report a bug (cause 3 in the same section).

## Cameras do not play on a second PC

After the first sync, PC B lists the same cameras as PC A, but a camera can still show no picture
there. **Settings > Accounts & bridges > Peeper account** says what is left to do on this PC:
"3 cameras on this PC wait for their password." counts the cameras that still have no password
here and goes down as you type each one, and "2 records could not be opened on this PC." means
this PC may be missing an older key (sign in again, or approve this PC from the first PC), or the
records came from a newer Peeper (update Peeper on this PC).

The usual causes, in order:

1. **The camera password did not arrive.** A password syncs only while **Sync camera passwords**
   is on, and only to a camera with the same host, ports and user name. If you just turned the
   switch on, passwords synced earlier arrive at the next full sync: when Peeper starts, or within
   6 hours. Otherwise open the camera on PC B and enter its password once.
2. **Camera hosts are LAN addresses.** A synced camera keeps the address PC A uses, such as
   `192.168.1.20`. That address only works inside the network the camera is on. A PC on another
   network (an office, a phone hotspot, another home) cannot reach it without a VPN, Tailscale or a
   relay that brings the two networks together.
3. **Same router, different network.** A PC on Wi-Fi can fail to reach cameras that are wired to
   the same router. Common reasons: the router isolates Wi-Fi clients (AP or client isolation), the
   PC is on a guest SSID, or the router puts Wi-Fi and wired devices in separate subnets or VLANs.
   Join the main Wi-Fi network, or turn off isolation for it in the router settings.

To check from PC B, in PowerShell, with the camera address and ports shown in the camera's
settings in Peeper:

```powershell
ping <camera-ip>
Test-NetConnection <camera-ip> -Port 554          # RTSP, the video stream
Test-NetConnection <camera-ip> -Port <onvif-port> # ONVIF, often 80, 8000 or 8899
```

`TcpTestSucceeded : True` for both ports means PC B can reach the camera, and a password is the
only thing left. If the ping or a port fails, the network is the problem, not Peeper. Some cameras
do not answer ping, so the port checks are the ones that count.

## Sharing a Supabase project with another app

Use this only if you cannot create a project of your own. Peeper keeps all of its database objects
in the schema `peeper` (private helpers in `peeper_private`) and touches nothing else, so it can
live beside another app. The Peeper client sends the header `Accept-Profile: peeper` (reads) or
`Content-Profile: peeper` (writes) on every `/rest/v1/...` call, so the Data API must expose that
schema.

Do these steps in the shared project, in this order. Each step says what to keep, because the
other app depends on the existing settings.

1. **Run the migration.** Use the SQL editor or `supabase db push`, as in step 2. It creates the
   schemas `peeper` and `peeper_private` and nothing in `public`.
2. **Expose the schema.** Open **Project Settings > Data API > Exposed schemas**. Add `peeper` and
   keep every schema that is already listed. Do **not** add `peeper_private`: its helpers must not
   be reachable through the API. Save.
3. **Enable Google.** Open **Authentication > Sign In / Providers**, select **Google**, turn it on
   and paste the client ID and secret from Google Cloud (steps 3.1 and 3.2). Do not turn off a
   provider that the other app uses. **Email** and **Anonymous sign-ins** may stay
   off only if nothing else in the project needs them; Peeper needs neither.
4. **Add the loopback redirect.** Open **Authentication > URL Configuration > Redirect URLs** and
   add `http://127.0.0.1:*/auth/callback`. Keep every entry that is already there. Do not change
   **Site URL** if the other app relies on it. The allow-list belongs to the whole project, so
   after this step any app in the project can redirect to a loopback address. The other app
   should use PKCE, so that an authorization code sent to a loopback address is useless without
   its code verifier.
5. **Set the repository variables.** Use the shared project's URL and anon key for `PEEPER_SYNC_URL`
   and `PEEPER_SYNC_ANON_KEY` (step 5). The anon key is the same one the other app uses.
6. **Run the live check** (step 7). It reads the tables from the schema `peeper`.

### Warning: accounts are shared and can be linked

Supabase Auth is shared by the whole project: the users, the providers and the redirect allow-list
belong to the project, not to one app. Supabase also links identities that have the same verified
e-mail address automatically. So if you sign in to Peeper with a Google account whose e-mail is the
same as your account in the other app, the sign-in can land on the same `auth.users` row, and the
Peeper access and refresh tokens are then also valid for the other app's API.

Use a different e-mail address for each app: sign in to Peeper with a Google account whose e-mail
differs from the other app's owner account.

### Warning: open sign-up makes any Google account a user

With Google sign-in switched on and sign-up open, any Google account can sign in and becomes an
`authenticated` user of the whole shared project, not only of Peeper. So the other app's Row Level
Security policies must check the owner's uid or a claim, never `to authenticated using (true)`.
If you want fewer strangers in the project, restrict sign-up with a `before-user-created` Auth
hook or an allowlist.

Row Level Security keeps the data apart: each app's tables are in their own schema, and a policy
in one schema grants nothing in another. The anon key is public for both apps anyway. The shared
account and token is the one thing the schemas do not separate. The reasoning is in
[ADR-0051](adr/0051-account-and-e2e-sync.md).

## Troubleshooting

| What you see | Cause and fix |
|--------------|---------------|
| Settings says "Local mode" and shows no sign-in button. | The build has no URL or key, or the URL is not `https`, or the **Cloud sync** switch in Settings is off. Check the two repository variables, then build again. For a local MSI, set both variables in your shell before `scripts\installer.ps1`, which stops when they are missing unless you pass `-NoSync`. A release build ignores environment variables at run time. |
| The browser shows "redirect URL not allowed" or goes to the Site URL. | The loopback is not on the allow-list. See step 4. |
| Google shows "Error 400: redirect_uri_mismatch". | The Google client's redirect URI is not exactly `https://<project-ref>.supabase.co/auth/v1/callback`. See step 3.2. |
| Google shows "Access blocked: app has not completed verification" or "403: access_denied". | The consent screen is in Testing and your account is not a test user. Add it, or publish the app. |
| Peeper shows a sync error such as "Invalid schema: peeper". | The Data API does not expose `peeper`. Add it under **Project Settings > Data API > Exposed schemas** and keep the schemas that are already listed. |
| Peeper says "no connection". | A Free project that has been idle for about a week is paused. Open the dashboard and restore it. |
| Peeper signs you out at the next start. | The refresh token was refused, for example because you revoked access in your Google account or removed the user in Supabase. Sign in again. |

### If sign-in fails

When sign-in fails, or a sync round cannot reach the service, the error under
**Settings > Accounts & bridges** ends with a short code, for example "Peeper could not reach
the sync service. Check your connection and try again. (code: browser_launch)". The same code
is in the log.

The log is in `<install dir>\data\logs\`. For a default install that is
`%LOCALAPPDATA%\Programs\Peeper\data\logs\`. There is one file per day, named
`camdeck.YYYY-MM-DD.log`, and Peeper keeps the last 7 days. Each sign-in step writes one line
with the target `sync`. Peeper never writes web addresses, sign-in codes, tokens, e-mail
addresses, account ids, recovery codes or camera data to these lines.

| Code | Meaning |
|------|---------|
| `random_source` | Windows could not give Peeper random bytes for the sign-in. Restart the PC. |
| `listener_bind` | Peeper could not open a local port for the browser to answer on. A firewall or security tool may block it. |
| `browser_launch` | Windows could not open the default browser. Set a default browser and try again. The log line has the number Windows returned (for example 31: no browser is set for web links). |
| `timeout` | The browser did not come back within the time limit. Sign in again and finish in the browser. |
| `cancelled` | You clicked **Cancel** while Peeper waited for the browser. |
| `denied` | The sign-in page refused or you declined access. |
| `callback_io` | The browser answer could not be read. Try again. |
| `exchange_http_<status>` | The sync service answered the sign-in with this HTTP status, for example `exchange_http_400` (the sign-in code was refused) or `exchange_http_503` (the service is busy or down). |
| `exchange_answer` | The sync service answered, but the answer could not be used. Update Peeper. |
| `tls` | The secure connection failed. Check the PC's date and time, and any proxy or antivirus that inspects HTTPS. |
| `offline` | Peeper could not reach the sync service. A name that cannot be looked up (DNS) also shows as `offline`. Check your connection. |
| `network` | Another network error. Try again later. |
| `clock_skew` | This PC's clock is far from the service's clock. Set the date, time and time zone. |
| `store_write` | Windows Credential Manager would not save the sign-in. Sign in to Windows with your own account and try again. |
| `awaiting_approval` | Written to the log only: the account is Strict and this PC waits for approval from another device. |

For more detail, set the `CAMDECK_LOG` environment variable before you start Peeper:
`CAMDECK_LOG=debug` for everything, or `CAMDECK_LOG=sync=debug` for sync only.

## Keeping the project healthy

- A Free project pauses after about a week without activity. Restoring it from the dashboard
  keeps the data. A keep-alive request or the paid plan avoids the pause; both are your choice.
- The schema is changed only through new files in `supabase/migrations/`. Never edit a deployed
  file; add a new one.
- If you think the anon key was misused, replace it in **Project Settings > API Keys** (the
  dashboard decides which rotation options your project has), update the repository variable and
  release again. Builds with the old key stop signing in.
