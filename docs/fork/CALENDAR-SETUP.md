# Connecting Google Calendar

Meetnote reads your Google Calendar through a small "app registration" that you own in Google Cloud. This is free and takes about 15 minutes, once. Do it in a browser signed in to a personal Google account (not a locked-down work account).

## 1. Create a Google Cloud project

1. Open <https://console.cloud.google.com/projectcreate>.
2. Project name: `Meetnote`. Click **Create**.
3. Wait for the notification, then click **Select project** (or pick "Meetnote" in the project list at the top of the page).

## 2. Switch on the Calendar API

1. Open <https://console.cloud.google.com/apis/library/calendar-json.googleapis.com>.
2. Check the top of the page says "Meetnote", then click **Enable**.

## 3. Set up the sign-in screen

1. Open <https://console.cloud.google.com/auth/overview> and click **Get started**.
2. App name: `Meetnote`. User support email: choose your address. **Next**.
3. Audience: **External**. **Next**.
4. Contact information: your email address. **Next**.
5. Tick the agreement box, **Continue**, then **Create**.
6. In the left menu click **Audience**, then **Publish app**, then **Confirm**. The status changes to "In production". (Without this, Google signs you out every 7 days.)

You do not need to add scopes, test users, a logo or to submit anything for verification.

## 4. Create the client ID and secret

1. In the left menu click **Clients**, then **Create client**.
2. Application type: **Desktop app**. Name: `Meetnote`. Click **Create**.
3. A box shows the **Client ID** and **Client secret**. Leave it open (or click **Download JSON** to keep a copy somewhere private).

## 5. Enter them in Meetnote

1. Meetnote → **Settings** → **Calendar**.
2. Paste the Client ID and the Client secret, click **Save**. macOS may ask for your login password so Meetnote can use the Keychain – click **Always Allow**.
3. Click **Connect a Google account**. Your browser opens:
   - choose the account;
   - on "Google hasn't verified this app" click **Advanced**, then **Go to Meetnote (unsafe)** – this warning appears because the registration is your own and unreviewed;
   - tick the calendar permission if it is shown as a checkbox, then **Continue**.
4. The browser says "Google Calendar is connected". Back in Meetnote the account is listed as Connected.
5. Repeat step 3 for each further account (for example work).

## Notes

- A work (Google Workspace) account may refuse with "Access blocked: your organisation's admin must approve this app". Only that organisation's administrator can allow it.
- Access is read-only (`calendar.events.readonly`) plus your email address, which Meetnote uses to label the account.
- To revoke access at any time: <https://myaccount.google.com/permissions> → Meetnote → Remove access. Or use **Disconnect** in Meetnote.
- The client secret and sign-in tokens are stored only in your macOS Keychain (item "com.stigwart.meetnote.calendar").
