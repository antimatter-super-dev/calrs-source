# One scheduler, multiple business domains

This fork adds team branding to calrs v2.0.0. One process serves one database,
dashboard, calendar integration and availability engine. Teams share hosts.
These settings control presentation and mail delivery. They do not create
independent customer databases or change which bookings an administrator can see.

## Add a business

1. Create a team on the shared dashboard. Add the host and make a public team
   event. Copy the stable team ID from the team's dashboard settings URL
   (`/dashboard/teams/<id>/settings`). Set the public team name and profile there.
2. Put a JSON array like the one below in a read-only directory outside the
   checkout. Use real team IDs and lowercase DNS names. Add one entry per
   business. Only `team_id`, `domain` and `name` are required.
3. Keep `CALRS_BASE_URL` set to the shared HTTPS origin. Mount the directory at
   `/etc/calrs/brands:ro` and set `CALRS_BRANDS_FILE=/etc/calrs/brands/brands.json`.
   Place any logo or favicon beside the file (PNG, JPEG or WebP, up to 2 MiB).
4. Keep SMTP secrets in the app environment. Restart after editing configuration.
   Unknown team IDs, repeated teams or domains, invalid entries, unreadable
   assets and missing named credentials stop startup. Keep a copy of the last
   working configuration. Unset the file variable for upstream single-host behavior.
5. Verify the hostname at the origin before publishing it. Point the new hostname
   to the **same** tunnel and preserve its Host header. Keep the shared hostname
   behind Access, with guest exceptions including `/source`. On business hosts
   route only public pages and assets. Keep the origin off public ports.
   Remove the public hostname from the tunnel before rolling back to upstream.

```json
[
  {
    "team_id": "replace-with-team-id",
    "domain": "book.example.org",
    "name": "Example Studio",
    "aliases": {"demo": "studio-demo"},
    "accent": "#126B65",
    "logo": "studio.png",
    "favicon": "icon.png",
    "from_email": "meet@example.org",
    "smtp_password_env": "CALRS_BRAND_SMTP_STUDIO"
  }
]
```

The domain binds to a team ID. Remove its binding and restart before editing
the slug or deleting the team. Keep old domains active for outstanding guest
links when changing domains. Personal events and unconfigured teams keep the
instance defaults. The shared host continues to serve existing links, sign-in,
OAuth callbacks, the dashboard and API. Use one Google OAuth callback at
`/dashboard/sources/google/callback` on the shared origin.

## Guest routes

On a business hostname, `/` redirects to the team's profile. A single path
segment matching a public event slug (letters, digits, underscores or hyphens)
redirects to `/team/<team>/<event>`. Query strings survive. Prefer canonical
links for invites, embeds and event names that collide with asset paths.
Use `/team/<team>/*`, `/booking/*`, `/brand-assets/*`, `/avatar/*`,
`/team-avatar/*`, `/fonts/*`, `/static/intl-tel-input/*`, `/embed.js`
and `/source` as appropriate. A booking action must belong to the same
team and still passes the upstream token checks. Dashboard and OAuth routes
return 404 on business domains. Avoid cache rules for HTML, booking actions
and dashboard responses. Use the dashboard to preview internal events.

One creator may need distinct event slugs across teams. Set the optional
`aliases` map to give each domain its own `/demo` link. Each value is a real
event slug on that team. An alias takes priority over the same short slug,
and returns 404 if its target is missing, disabled or private. Leave the shared
guest email footer blank or neutral unless every event has an explicit footer.

## Time format

Set `CALRS_TIME_FORMAT=12` to write times as "4:00 PM" in every email and, by
default, on every guest page. Unset or `24` keeps the 24-hour times. A guest can
still switch the format on the slot page. That choice carries to the team page,
the booking form and the confirmation. Emails, the reschedule banner and the
cancel, approve, decline and claim pages always use the instance format. The
dashboard, SMS, calendar files, webhooks and the API are unchanged. It applies to
the whole instance. Any other value stops startup.

## Email

Configure one working SMTP relay in calrs. For Resend use smtp.resend.com,
port 587, STARTTLS and username `resend`. Use a verified sender for the
instance and each brand. The team name supplies the sender label, with the
host's name and Reply-To where calrs adds them. The address and password
inherit the relay defaults when omitted. For separate sending permissions
use a sending-only key per domain, referenced by an environment variable
starting with `CALRS_BRAND_SMTP_`. Never put a key in JSON. No account
password or API key is required in the frontend. Configure optional guest
email footers per event in calrs. Service notices use the instance settings.

## Verification and source distribution

Run `cargo fmt --check` and `cargo test --locked`. Build with
`docker build -t calrs-branded .` from a clean checkout. The Dockerfile
packs the corresponding Rust source, templates, assets, dependencies vendored
in this tree, lockfile, license and build instructions. The running application
serves this archive at `/source`. Keep the route public on guest domains.
For a native build place the same archive in the working directory as
`calrs-source.tar.gz` before exposing the app. Never include runtime data,
credentials or operator files in the archive.

Before rollout, check both domains in a signed-out browser. Confirm each
profile, accent, icon, event form, embedded picker, calendar file, guest
message and cancellation link. Check that a booking blocks the same host
on the other team. Verify the dashboard still uses the shared origin. Verify
`/source` downloads a usable archive. Changes to this fork do not migrate
the SQLite database.
