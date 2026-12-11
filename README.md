# Orthanc Portal

A web front-end for an **Orthanc PACS** (recent releases), written in Rust. One website, two doors:

* **Intranet**: the whole portal for your staff (accounts, each limited by their permissions).
* **Internet** (through a **Cloudflare Tunnel**): **by invitation only**. Nobody outside has an account. A staff
  member **shares one study**: the portal creates a **link** and a generated **password**. The guest opens the
  link, types the password, and sees that one study: its details and series, a button to **view it online**
  (OHIF) and a button to **download it as a ZIP**, with the **time left** and the **downloads left** shown.

| Feature | Intranet (staff) | Internet (guest with an invitation) |
|---|:---:|:---:|
| Search studies and series, filter by modality (CT, MR, US, RX...), date, patient... | yes | no |
| View in **Weasis** (desktop viewer) | yes | **no** (it would download the images) |
| View in **OHIF** (in the browser, nothing to install) | yes | yes, **only the shared study** |
| **Preview thumbnails** next to every study and series | yes | no |
| **Share a study**: link + password, valid 48 hours by default, 1 download by default (both adjustable) | yes (`share`) | - |
| Download as ZIP | yes (`download`) | only the shared study, **as many times as the link allows** |
| **Your own branding**: browser window title, website icon (favicon), logo, portal name, **colours**, light / dark | set by admins | shown on the invitation page |
| **A simple layout**: icons on the left, the recent studies and a drag & drop upload area on the home page, a Help page | yes | - |
| Upload DICOM files / ZIPs | yes | no |
| **Send a study to a remote DICOM node** and follow the transfer | yes | no |
| User management, audit log | yes | no |
| **Configuration from the web**: Orthanc connection, ports, share links, sessions, upload limit, roles, **DICOM nodes**, portal name | yes (admins) | no |
| **Optional features**, each switched on or off by an administrator: actions on several studies, images / DICOM tags / PDF reports, delete, modify, anonymize, add a series, more viewers (Stone, VolView, WSI, MedDream, OHIF modes), one link for several studies, sending to Orthanc peers and DICOMweb servers, query / retrieve, worklists, Jobs and System pages, date / name formats and custom CSS (section 9b) | yes (with the permissions) | the multi-study links |
| **Two-step sign-in** (authenticator app), optional or required; **My account** (own password, email) | yes (set by admins) | - |
| **Upload links**: somebody outside sends you studies (a CD folder) with a link + password | yes (`share` + `upload`) | the upload page only |
| **Auto-forward rules**, **patient CD / USB export** with a viewer, **database backups**, **statistics**, **recently viewed** studies | yes | - |
| Talks to Orthanc **with an account or without one** (an Orthanc that only accepts a list of allowed computers) | choose in Settings | - |

One self-contained executable: the web UI is compiled into it, users and settings live in a SQLite file,
and the only other thing it needs is Orthanc (yours: **three ways to install it**, see section 3).

### Complete feature list

Everything the portal does, by area. Features marked *(switch)* can be turned on or off by an administrator;
the section in brackets has the details.

**Finding studies** (sections 6, 9b)

* Search **studies** by patient name, patient ID, birth date, sex, other patient IDs, description, accession
  number, referring / requesting physician, institution, modality, study dates, StudyInstanceUID and labels;
  "contains" by default, `*` / `?` wildcards, `"exact"` values.
* Search **series** directly (with body part), each shown with its patient and study.
* **Modality buttons** (CT, MR, US, RX = CR + DX...): order, visibility and codes chosen by the administrator,
  plus a box for any other code.
* Sorting by clicking column titles; **live search** while typing *(switch)*; **endless lists** or pages
  *(switch)*; columns, search boxes and study-window fields chosen and ordered in Settings.
* **Labels** on studies (urgent, teaching...), with counts, an allowed list, and any / all / without-labels
  filters *(switch)*.
* "All the studies of this patient" from any study; **a link to any search** (bookmark it, send it).
* **Quick dates** (today, yesterday, last 7 / 30 days) next to the date boxes, and **Export CSV** of every study a
  search finds, for a spreadsheet *(switch)*.
* **Notes on studies** for the staff, with who wrote them and their history *(switch)*.
* **Preview thumbnails** of studies and series *(switch)*, cached in memory.
* **Recently viewed**: each person's own list of the studies they opened last, on the home page *(switch)*.

**Viewing** (sections 7, 9b)

* **OHIF** in the browser (automatic / always / never) and **Weasis** on the desktop *(switch)*, both
  through the portal's own read-only DICOMweb proxy: Orthanc is never exposed.
* **More viewers** *(switch each)*: OHIF modes (MPR, 3D volume, TMTV, segmentation, microscopy), Stone Web
  Viewer, VolView, the whole-slide viewer for microscopy, a MedDream address of your own; **Open together**
  for several studies.
* **Images, DICOM tags and PDF reports** of a series *(switch)*.

**Getting images in and out** (sections 9, 9b, 9c)

* **Upload** files, folders or ZIPs by drag and drop, with progress, speed, time left and an upload history.
* **Download** a study, a series or several studies as a ZIP, with or without a DICOMDIR; one DICOM file
  *(switch)*; a series as NIfTI *(switch)*; the ZIP name follows a template.
* **Patient CD / USB export**: images with their DICOMDIR, a page for the patient and **Weasis** (downloaded
  once, kept compressed, **branded** with the practice's name and logo and **locked** to the CD), another viewer
  or none *(switch)*.
* **Send** studies to DICOM nodes, and *(switch)* to Orthanc peers and DICOMweb servers; the **Transfers**
  page follows each one (progress, images, time left, outcome).
* **Query / retrieve** from other DICOM nodes or DICOMweb servers *(switch)*.
* **Auto-forward rules**: studies that arrive and match (modality, sending AE title, institution,
  description, labels) are sent on automatically and/or **announced by email** *(switch)*.
* **Modality worklists**: see, create, change and delete *(switch)*.
* **DICOM details**: a click on the description of a study (or of a series) opens a page with every DICOM
  tag of the study and of each of its series, with one filter box (permission `tags`).

**Changing the archive** (section 9b, each *(switch)* and its own permission)

* Delete studies, series and images; change patient / study / series details; move a study to another
  patient or a series to another study; anonymize; add a series of PDF reports or pictures.

**Sharing with people outside** (sections 8, 9c)

* **Invitation links**: a link plus a generated password for one study (or *(switch)* several ticked ones,
  every study of a patient, or every study with a label, from **Shares > New share...**), with a validity and a
  number of ZIP downloads; the guest views it in OHIF and downloads it,
  and sees the time and downloads left.
* Optional per link: an **anonymized copy** instead of the original *(switch)*, an **email to the creator**
  when it is opened or downloaded *(switch)*, sending the invitation **by email** (password left out unless
  ticked; *(switch)* an included password goes in a **separate email, without the link**).
* The **Shares** page: time and downloads left, openings, **QR code** *(switch)*, show the password again
  *(switch)*, edit (more time, downloads, a new password), revoke.
* **Upload links** *(switch)*: somebody outside sends studies in (a CD folder) through a link plus a password;
  they see nothing of the archive and can never add images to an existing study.

**Several Orthanc servers** (sections 5, 12)

* Add more Orthanc servers in **Settings > Orthanc** (name, address, account, badge colour, Test connection);
  with one server nothing changes on the pages.
* **One search over every server**, merged in the chosen order: the same study on two servers is one row with
  both badges (**Open the copy on...**), and a server that does not answer is named while the others' results
  are shown; the total of studies counts each study once, with each server's count.
* Viewers read each study from its server; **send** from each server, **copy a study to another server**,
  **upload** and **upload links** into a chosen server, **auto-forward** on every server, and a server choice on
  Jobs, System, DICOM nodes, worklists, query / retrieve and Statistics.
* **Which servers each account or role may use**: the other servers' studies do not exist for it.

**Accounts and security** (sections 5, 9c, 11)

* Staff accounts with **twelve permissions** and editable **roles**; the last administrator cannot be removed.
* **Two-step sign-in** with any authenticator app: off, optional or required, with recovery codes and an
  administrator reset.
* **My account**: one's own password and email address *(switch)*, and two-step sign-in.
* Argon2 passwords, lockout after failed sign-ins (per account and per address), sessions that end when an
  account is disabled or its password changes.
* Two separate listeners: the staff portal on the intranet, only invitation and upload links on the internet
  (Cloudflare traffic is refused on the staff port); guests are confined to their study by the server.
* An **audit log** of every sensitive action, with a retention period: **who viewed which patient's images**
  (study window, viewers, downloads, sends, shares, CDs), searchable by patient, study, user, action, text and
  dates, **exported as CSV**, and an *Access history* button on each study for administrators.
* **Accounts limited to the studies of some labels** (a referring vet, a department), per account or per role:
  the other studies do not exist for them.
* A **recycle bin** for deleted studies and series (restored by an administrator), and an optional **retention
  rule** (delete the studies older than N years, except those with a *keep* label) *(switch each)*.

**Administration** (sections 4, 9c)

* **Everything configured from the browser**, applied at once: Orthanc connection (with or without an
  account, **Test connection**), ports, share links, email, sessions, roles, DICOM nodes (with **Test**).
* **Jobs** page (pause, resume, cancel, retry) and **System** page (version, storage, plugins, log level,
  metrics, Orthanc's log, read-only REST API browser) *(switch each)*.
* **Statistics**: studies per month and modality, links, transfers, sign-ins, who uploads / shares / downloads
  most *(switch)*.
* **Backups** of the portal's database: automatic, on demand, or downloaded *(switch)*.

**Look and language** (section 4)

* **Branding**: window title, website icon, logo, portal name, login notice; **colours** and light / dark;
  a **colour for each modality button** (also its modality tags) and **for each label**, blended with the page so
  one choice reads well in both themes ("Default" keeps the built-in colours);
  the home page as a table or as cards; auto-refresh of the lists.
* **English and Spanish**, chosen per portal and per browser; date and name formats; custom CSS.

**Running it** (sections 3, 10, 15)

* One executable (web UI built in, SQLite), or Docker Compose with or without a bundled Orthanc, and a
  Cloudflare Tunnel for the internet side.
* **New versions** *(switch)*: once a day the portal asks GitHub for its latest release; administrators are told,
  with the steps to update **this** installation (Docker, built from source, or the Windows program), and an
  **Update now** button (Docker with the updater service, and the Windows program).
* **Automatic updates** (Docker, optional): a small updater service installs each new release at night.

---

## 1. How the pieces fit

```
 Staff browser (intranet) ──► :8080 ┐
 Weasis (intranet)        ──────────┤   ┌────────────────┐  REST + DICOMweb   ┌─────────┐
                                    ├──►│ Orthanc Portal │ ─────────────────► │ Orthanc │
 Guest with an invitation link      │   └────────────────┘                    │  :8042  │
   ──► Cloudflare ──► cloudflared ──► :8081 (invitation links only)           └────┬────┘
                                                     C-STORE (Send to...) ──► remote DICOM nodes
```

* The program listens on **two ports**: `8080` (the staff portal, intranet) and `8081` (**invitation links
  only**, the one the Cloudflare Tunnel points to). The login, search, upload, send, share and admin routes
  are not even registered on `8081`: there is nothing to log in to.
* **Second safeguard:** a request that carries Cloudflare headers (`CF-Connecting-IP`, `CF-Ray`,
  `CDN-Loop: cloudflare`) is **refused on port 8080** (403). If someone points the tunnel at the wrong port,
  the internet gets an error, not the staff portal.
* Orthanc is never exposed: only the portal talks to it, **with its own Orthanc account, or without any
  account** when your Orthanc has no users and only accepts a list of allowed computers (section 3).

---

## 2. Requirements

* **Orthanc 1.12.5 or newer** (the portal uses the recent "extended find": database-side ordering,
  computed tags, list filters). The portal checks `GET /system` at start-up and in **Settings > Test
  connection**; against an older server, or an index without the `HasExtendedFind` capability, it logs an
  error and shows a red notice to administrators (it keeps running, so you can fix the address in Settings).
  There is no compatibility code for old versions. The latest release is recommended.
* Orthanc **DICOMweb plugin** (Weasis and OHIF both need it). Releases after 1.24 also need
  `"AllowedHosts": ["*"]` (or the list of the portal's host names) in the `"DicomWeb"` section of
  `orthanc.json`: the portal tells the plugin the address people use, and without that option the plugin
  refuses it ("Unable to trust the forwarded HTTP headers") and the viewers show no images. Older releases
  ignore the option, so it can be added now. **Test connection** says so when it is missing. The latest
  plugin (1.24) needs Orthanc 1.13.0 or newer.
* Orthanc **OHIF plugin**, configured with `"DataSource": "dicom-web"` (optional; without it the
  portal simply hides the browser-viewer button). The official `jodogne/orthanc-plugins` and
  `orthancteam/orthanc` Docker images include these plugins.

---

## 3. Quick start: three ways to install it

| | Method | Where | What it starts | Choose it when |
|:-:|---|---|---|---|
| **A** | **Portal + Cloudflare** (Docker Compose) | `deploy/existing-orthanc/` | the portal and the Cloudflare Tunnel | you **already have an Orthanc**. Intranet and internet work out of the box |
| **B** | **Everything** (Docker Compose) | `deploy/` | a **preconfigured Orthanc**, the portal and the Cloudflare Tunnel | you have **no Orthanc yet**. Intranet and internet work out of the box |
| **C** | **Bare metal** (the executable) | the project root | the portal only | you do not use Docker. The intranet works at once; for the internet you install `cloudflared` yourself (section 10) |

In A and B the tunnel needs a **Cloudflare tunnel token** (section 10). Without it, remove the `cloudflared`
service from the compose file and you have an intranet-only install.

### Option A: Docker Compose, portal + Cloudflare (you already have an Orthanc)

For a server that **already has an Orthanc** (on this computer, in another container or on another machine of
the network). `deploy/existing-orthanc/` starts the **portal and the Cloudflare Tunnel**, but not Orthanc.

```bash
cd deploy/existing-orthanc
cp .env.example .env            # edit it: ORTHANC_URL and TUNNEL_TOKEN
docker compose up -d
docker compose logs portal      # prints the first administrator's password if ADMIN_PASSWORD was left empty
```

1. **`ORTHANC_URL`**, for example `http://192.168.1.50:8042`. Use `http://host.docker.internal:8042` for an
   Orthanc on this same computer, or join the network of the container that runs Orthanc (the compose file
   explains each case at the top).
2. **`ORTHANC_USERNAME` / `ORTHANC_PASSWORD`** are optional: **leave both empty when your Orthanc has no users**
   and only accepts a list of allowed computers (see *Talking to Orthanc* below).
3. **`TUNNEL_TOKEN`**: the token of your Cloudflare tunnel. In the Cloudflare dashboard add a public hostname
   with service **HTTP `portal:8081`** (section 10), and type that public address in the portal under
   *Settings > Share links*.
4. Open `http://<server>:8080`, sign in as `admin` and press **Test connection** in *Settings > Orthanc
   connection*: it says whether Orthanc accepts the portal and, if not, why.

Things to know:

* The staff portal is published on `8080` and the invitation links use `8081`. If another program already
  uses one of them, change `INTRANET_PORT` / `INTERNET_PORT` (and `INTRANET_BIND`) in `.env` and run
  `docker compose up -d` (see [Changing the ports](#changing-the-ports)). The invitation-links port is **not
  published**: only the tunnel container reaches it over the Docker network. The intranet port must never be
  forwarded to the internet.
* The portal container is hardened (read-only file system, no Linux capabilities, no privilege escalation); the
  only thing it writes is its database, in the `portal-data` volume (**back it up**: users, audit log, settings).
* Apart from the ports, the values in `.env` are only the **initial** ones. After the first start, change them
  in the browser (*Settings*). Editing `.env` later does not change a portal that already started; start once
  with `RESET_SETTINGS=true` if you want to go back to the values of the file. The ports are the exception:
  they are applied on every start and are read-only in *Settings > Network*.
* The portal's ready-made image is downloaded from GitHub's registry (`ghcr.io/huma2000/orthanc-portal`, one
  for each release; `PORTAL_VERSION` in `.env` chooses it). It reports `healthy` / `unhealthy` through a
  built-in health check of the intranet port. To build it from the source instead, uncomment the `build:` lines
  of the compose file and use `docker compose up -d --build`.
* Updating: by itself with the updater service (see [Automatic updates](#automatic-updates-docker)), or
  `git pull`, `docker compose pull portal` and `docker compose up -d`. Users and settings are kept.

### Option B: Docker Compose, everything (Orthanc + portal + Cloudflare)

For a server **without an Orthanc yet**. `deploy/` starts a **preconfigured Orthanc**, the portal and the
Cloudflare Tunnel.

```bash
cd deploy
cp .env.example .env
# edit .env:
#      ORTHANC_PORTAL_PASSWORD=<a long random password: Orthanc and the portal both read it from here>
#      TUNNEL_TOKEN=<Cloudflare tunnel token, see section 10>
#      ADMIN_PASSWORD=<first portal administrator password, at least 10 characters (or empty: printed in the log)>
docker compose up -d
```

What the Orthanc is already set up with (`deploy/orthanc.json`, official `jodogne/orthanc-plugins` image):
the account the portal uses (its password is read from `ORTHANC_PORTAL_PASSWORD` in `.env`: there is no default
password, and nothing to edit in `orthanc.json`), the **DICOMweb** plugin (with `"AllowedHosts": ["*"]`, see above) and the **OHIF** plugin with the `dicom-web` data source,
DICOM nodes kept in its database (so the ones you add in the portal survive a restart), DICOM port `4242`
published for your scanners (`DICOM_PORT` in `.env`; remove that line if nothing sends images by DICOM) and its web port `8042`
**not published**: only the portal can reach it. Images and index live in the `orthanc-db` volume (**back it
up**). Pin a version tag in the compose file instead of `latest` for production.

Then follow steps 3 and 4 of option A (public hostname `portal:8081`, public address in the portal, **Test
connection**). Updating the portal: see [Automatic updates](#automatic-updates-docker), or `git pull`,
`docker compose pull portal` and `docker compose up -d`.

### Option C: bare metal, the executable (you already have an Orthanc)

Requires Rust (stable).

```bash
cargo run --release        # works with no configuration at all
```

If `ADMIN_PASSWORD` is empty, a random password is generated and printed **once** in the log on the first
start (the administrator is only created automatically when the user table is empty). Sign in on
`http://localhost:8080`, open **Settings > Orthanc connection**, enter your Orthanc address and, if it has
users, the account, then press **Test connection**. Optionally copy `.env.example` to `.env` to pre-fill values.
If `8080` or `8081` is already used on this computer, set `BIND_ADDR` / `REMOTE_BIND_ADDR` in `.env` before the
first start (see [Changing the ports](#changing-the-ports)).

For the internet, install `cloudflared` on the same server and point the tunnel's public hostname to
`http://localhost:8081` (section 10; `deploy/cloudflared-config.yml` is a ready-made example for a
locally-managed tunnel).

### Talking to Orthanc: with or without an account

Orthanc protects its REST API in one of two ways, and the portal works with both. You choose in
**Settings > Orthanc connection > How does Orthanc let the portal in?**

| Your Orthanc | Choose | What the portal does |
|---|---|---|
| **Has users** (`"AuthenticationEnabled": true` and `"RegisteredUsers"`) | **With an account** | Sends the user name and password (HTTP Basic) with every request |
| **Has no users** and only lets certain computers in (a firewall, a reverse proxy with `allow` / `deny`, or an `IncomingHttpRequestFilter` that checks the client address) | **Without an account** | Sends **no credentials at all**: the portal's computer has to be one of the allowed ones |

* "Without an account" is stored as an empty user name, and the saved password is erased. In the environment
  (first start only) it means leaving `ORTHANC_USERNAME` and `ORTHANC_PASSWORD` empty.
* An account that Orthanc does not need is harmless: Orthanc ignores the credentials.
* **Test connection** tells you which mode it used (*Connected to Orthanc 1.12.x without an account*) and, when
  Orthanc says no, why: a wrong account is reported as such; a refusal without an account says that Orthanc
  *refuses this machine* and that its allowed list must include the portal's address.
* Orthanc itself has no HTTP address list: it is done in front of it (firewall, reverse proxy) or with the
  `IncomingHttpRequestFilter` callback, which receives the client's address. Whatever you use, the question is
  the same: **which address does Orthanc see?**

| Where the portal runs | Orthanc is... | Orthanc sees the portal as |
|---|---|---|
| Directly on the server (option C) | on the same computer | `127.0.0.1` |
| Directly or in Docker | on another computer | this server's LAN address (Docker translates the container's address) |
| Docker | on this same computer | an address of Docker's private network (`172.x.x.x`), **not** `127.0.0.1` |
| Docker, joined to the network of Orthanc's container | in another container | the portal container's address on that network (`172.x.x.x`) |
| Docker with `network_mode: host` (Linux) | on the same computer | `127.0.0.1` or the server's own address |

When the allowed list is the problem, the simplest fixes are to allow the whole Docker range (for example
`172.16.0.0/12`) or the server's address, or to run the portal with `network_mode: host`. The log of Orthanc
(or of the reverse proxy in front of it) shows the address it actually sees.

---

## 4. Configuration: from the web interface

Sign in as an **administrator on the intranet** and open **Settings**. Everything applies **immediately**,
without restarting. These screens do not exist on the internet-facing port, and every route behind them
requires the `admin` permission.

Settings is organised in **tabs**. The first five are one form, saved together with **Save settings** (values
typed in one tab are kept while you visit another, until you leave Settings). The last three are separate
screens whose changes apply at once.

| Tab > section | What you can change |
|---|---|
| **General > Branding** | **Browser window title**, **website icon**, **logo**, portal name, whether the name is shown next to the logo, notice shown on the login page (see below) |
| **Search & labels > Modality buttons** | The quick modality filters of the Studies and Series pages: order, shown / hidden, label, **colour**, DICOM codes, description; add, remove, restore defaults (the *Other codes* box is always shown). A button's colour is also the colour of the modality tags of its codes everywhere, the invitation page included |
| **Appearance > Colours** | Light / dark / automatic, and the **accent**, **header**, **icon column** and **page background** colours (each can go back to the built-in one). Previewed at once, kept when saved (see [The layout and the colours](#the-layout-and-the-colours)) |
| **Search & labels** | The modality buttons; the columns of the studies tables and the boxes of the Studies search (which ones, in which order); the fields of the study window; live search on or off and its minimum number of letters; endless lists on or off; **labels on or off altogether**, the allowed labels, whether their counts are shown, and the **colour of each label** (its tags and filter button) |
| **Features** | Every optional feature of section 9b, each on or off, the name of downloaded ZIP files, and the **More viewers** (Stone Web Viewer, VolView, whole-slide viewer: automatic / always / never; a MedDream address; the OHIF modes offered) |
| **Appearance > Language, dates, names and style** | The **language** of the portal (English or Spanish, see [Languages](#languages-english-and-spanish)), how dates (17-05-2024 by default, 2024-05-17, 17/05/2024, 05/17/2024, 17.05.2024, 17 May 2024) and patient names (DOE, JOHN / JOHN DOE / DOE^JOHN) are written everywhere (pages, dates and times of the lists, the invitation page, rule emails), and **custom CSS** added after the portal's own (also on the invitation page; no `@import` or `url(...)`) |
| **Appearance > Home page and icons** | How many recent studies the home page shows, which ones (last received / newest study date) and how (the Studies table, or cards with big previews), card size, the two texts of the home page, the total of studies in the header, names under the icons; auto-refresh of the recent studies and of Transfers (each on or off) and its interval (30 s by default, 5 s to 1 hour) |
| **General > Viewers and uploads** | Show the **Weasis** button (on / off), show the **OHIF** button (automatic / always / never), largest uploaded file, preview thumbnails on/off and their cache size |
| **Orthanc > Orthanc connection** | Address; **with an account** (user name + password, write-only: never sent back to the browser) **or without an account** (for an Orthanc that only accepts a list of allowed computers); **Test connection** (mode used, version, DICOMweb/OHIF plugins, number of DICOM nodes; works on values you have typed but not yet saved); the optional **folder of Orthanc's log files**, for the System page |
| **Network & sharing > Network** | Intranet address, enable/disable the internet listener (invitation links only) and its address, optional fixed public address for Weasis |
| **Network & sharing > Share links** | **The public address of the share links** (your Cloudflare hostname; sharing stays off until it is set), the default and maximum validity (hours) and the default and maximum number of ZIP downloads |
| **Network & sharing > Email** | The mail server that sends share invitations (optional): server, port, encryption (STARTTLS / TLS / none), sign-in with a user name and password (write-only) or **Microsoft 365 OAuth 2.0** (tenant, client ID, client secret: write-only), sender address, a text added at the end of every email, and **Send a test email** |
| **Security & roles > Sessions and sign-in security** | Session length, Weasis link validity, failed sign-ins before lockout, lockout length, secure-cookie mode, how long to keep the audit log (default 15 days, 0 = forever) |
| **Security & roles > Roles** | The role shortcuts offered in the user form (add, rename, change permissions, restore defaults) |
| **Users** | Accounts, permissions, enable/disable, password reset |
| **DICOM nodes** | Remote DICOM systems Orthanc sends studies to: add, edit (with a description shown to the staff), delete, **Test** (DICOM ping) |
| **Audit log** | Every change above is recorded (setting names only, never values or passwords) |
| **Jobs** | Every Orthanc job (sending, retrieving, modifying, archives...): state, progress, run time, what it works on; **Pause**, **Resume**, **Cancel**, **Retry** |
| **System** | Orthanc's version, database, DICOM AE title and port, storage limits; the numbers of patients, studies, series and images and the disk used; every plugin with its version; Orthanc's **log level** (default / verbose / trace); its Prometheus **metrics**; when switched on, a read-only view of **any address of Orthanc's REST API**; and at the bottom **Orthanc's log** (see below) |
| **About** | The portal's version and build, how it was installed, how long it has been running, its database file and size; each Orthanc server with its version; the portal's licence (BSD 3-Clause) with its full text; the libraries it is built from with their licences, and their full notices (all built into the program, so available without internet access) |

In the rest of this document *Settings > Share links* means the **Share links** section (here in the
*Network & sharing* tab), and so on. The red "Orthanc" notice and the *Share...* dialog open the right tab.

### Orthanc's log on the System page

Orthanc's REST API can change its log level but cannot send the log itself, so the portal reads Orthanc's
**log files**. Orthanc writes them only when it is started with `--logdir=<folder>` (one file per start,
`Orthanc.log.YYYYMMDD-hhmmss.ffff`; the Windows installer uses `C:\Program Files\Orthanc Server\Logs`,
Linux packages `/var/log/orthanc`). Enter that folder, **as the portal sees it**, in *Settings > Orthanc >
Folder of Orthanc's log files*. *Configuration > System* then shows, at the bottom, the last 200 to 5,000 lines
of the newest file (or of another file of the folder), coloured by level, with *warnings and errors* / *errors
only*, a search box, *Refresh* and *Download the file*. Only plain log-file names of that folder are read
(never another path, never a link), and every read is in the audit log: the log can contain patient names and IDs.

* **Option B (everything in Docker)** does it already: Orthanc runs with `--logdir=/var/log/orthanc` on a shared
  `orthanc-logs` volume that the portal mounts read-only at `/orthanc-logs` (`ORTHANC_LOG_DIR`). The log then no
  longer appears in `docker compose logs orthanc`.
* **Option A** (your own Orthanc in Docker): start Orthanc with `--logdir`, mount that folder into the portal
  container read-only and enter its path in the setting (or set `ORTHANC_LOG_DIR` before the first start).
* **Option C** (bare metal): enter Orthanc's log folder; the portal's account must be allowed to read it.

### New versions: the update check

Once a day the portal asks GitHub's public list of releases (`huma2000/orthanc-portal`) whether a newer version
is published; nothing about the installation is sent. **Administrators** then see a notice on every page (it can
be hidden for that version), and *Settings > General > New versions* shows this version, the latest one, its
notes and **how to update this very installation**, step by step, with the commands to copy, and **Update
now** where the portal can install it itself (below). The portal works out how it was installed:

| Installed | How it knows | The steps it gives |
|---|---|---|
| **Docker Compose** (options A and B) | the image says so (`PORTAL_INSTALL=docker`), and each compose file names its folder (`PORTAL_COMPOSE_DIR`) | `cd <source>/<that folder>`, `git pull`, `docker compose pull portal`, `docker compose up -d`, `docker compose ps` |
| **Built from the source** (option C) | the program runs from a cargo build folder (`target/release`, `target/debug`...) | `cd <source folder>`, `git pull`, `cargo build --release` (`cargo build` for a debug build), then restart (`systemctl restart` when it runs as a systemd service) |
| **A program file from a release** | anything else | download the zip for this operating system, check its SHA-256, stop the portal, replace the program, start it again; when the release has no program for this system, build it from the source |

Users, settings, links and studies are always kept (database, Docker volumes, Orthanc). Untick *Check for new
versions once a day* where the portal must not reach the internet; **Check now** still works.
`UPDATE_CHECK_URL` replaces GitHub's address (a mirror; the tests point it at their fake server). API:
`GET /api/admin/updates`, `POST /api/admin/updates/check`, `POST /api/admin/updates/install` (administrators).

**Update now** installs the newer release from the portal, after a confirmation. Everyone is signed out while
the portal restarts (a minute or two); the page reloads by itself. Each attempt is in the audit log
(`update_started`, then `updated` or `update_failed`); the portal also writes `updated` whenever it starts
with a new version, however it was updated.

| Installed | What Update now does |
|---|---|
| **Docker Compose with the updater service** | asks the updater (below) to download the portal's new image and recreate its container. The portal itself never touches Docker |
| **The Windows program** (`orthanc-portal.exe` from a release) | downloads the release's zip from GitHub, checks it against the release's `.sha256` file, puts the new program in place of the running one (the old one is kept as `orthanc-portal.exe.old` until the next start) and restarts: started from a window, the new version starts in the same window; run as a **Windows service** (NSSM, WinSW...), the portal stops with exit code 3 and the service manager must start it again (its default for NSSM; for WinSW: `<onfailure action="restart"/>`). The account running it must be allowed to change the program's folder |
| Docker without the updater, built from the source, other systems | not offered: the steps above |

### Automatic updates (Docker)

Each release publishes the portal's image on GitHub's registry: `ghcr.io/huma2000/orthanc-portal:<version>`,
`:<major>.<minor>`, `:<major>` and `:latest` (`.github/workflows/docker-image.yml`). The compose files use
`:${PORTAL_VERSION}`, `1` by default: the newest 1.x version.

The compose files also have an **optional updater service** (a [Watchtower](https://github.com/nicholas-fedor/watchtower),
maintained fork). It is off until you start it:

```bash
# in the folder of your compose file; in .env:  UPDATER_TOKEN=<the output of: openssl rand -hex 32>
docker compose --profile autoupdate up -d
```

* Every night (`AUTO_UPDATE_SCHEDULE`, 04:00 by default, in the time zone `TZ`) it checks whether a newer
  image of the portal's `PORTAL_VERSION` is published, and if so downloads it and recreates the portal's
  container with it (same settings, same volumes). `AUTO_UPDATE_NIGHTLY=false`: only when asked.
* **Update now** in the portal asks it to do the same at once.
* It only touches the containers labelled for it: the portal. Orthanc and cloudflared are never updated by it.
* It is the only container with Docker's socket (which gives full control of Docker). It publishes no port, its
  only network is shared with the portal alone, and it answers only requests that carry `UPDATER_TOKEN`.
* An exact `PORTAL_VERSION` (`1.1.0`) keeps the portal on that version: the updater then has nothing to do.
* Without the updater, update by hand: `docker compose pull portal` and `docker compose up -d`.

### Languages: English and Spanish

The portal speaks **English** and **Spanish (Spain)**. *Settings > Appearance > Language* sets the language for
everyone: the staff portal, the **invitation page** guests see and the **invitation emails** (and the test email).
Each person can still choose the other language **for their own browser** in the small menu at the top of the
page (also on the login page and on the invitation page); the choice is remembered in that browser. Dates and
numbers follow the language (17 may 2024, 1.234), and the server's messages (errors, test results) are translated
too. `PORTAL_LANGUAGE=es` sets the language before the first start (like the other start-up values).

How it works, for whoever maintains it: the interface is written in English in `static/app.js` and
`static/share.js`. `static/i18n/es.json` maps each English text to its translation: `texts` for the interface,
`messages` for the server's messages (their `{names}` match any value, so "Unknown setting 'x'" is found). Plain
texts are translated as the page builds them; a text with values goes through `t("Send {n} studies", { n })`.
A text missing from the file simply shows in English. `tests/ui_tests.js` checks that every `t()` text has its
Spanish translation with the same `{names}`. To add a language: copy `es.json` to `<code>.json` and translate
the values, then add the code to `Language` (`src/settings.rs`), to `LANGUAGES` (`src/routes/settings.rs`), to the
`language` options of Settings (`static/app.js`), to the emails (`src/mailer.rs`) and serve the file
(`src/routes/mod.rs`).

### Branding: make it yours

*Settings > Branding* lets each practice give the portal its own identity. Everything shows **immediately**,
including to people who are already signed in, and on the invitation page that guests see.

| Item | Details |
|---|---|
| **Browser window title** | The text of the tab and window (max 80 characters). Empty = the portal name. |
| **Website icon** | PNG, ICO, SVG, JPEG, WebP or GIF, up to 256 KB; square and at least 64 x 64 px works best. Shown in the tab and in bookmarks. |
| **Logo** | PNG, JPEG, WebP, GIF or SVG, up to 1 MB. Shown in the header (up to about 56 px high) and on the login page, where it sits above the portal's name, both centred. It sits on a **light plate**, so a dark logo stays readable on the dark bar. A wide logo with a transparent background looks best. |
| **Portal name** | Text next to the logo and the login heading. Untick **Show the portal name next to the logo** when the logo already contains the name (it is then kept as the logo's accessible text). |
| **Login notice** | Optional message under the login heading. |

The logo and the website icon are saved **as soon as you choose a file** (they do not wait for *Save settings*);
*Remove* brings back the built-in mark. They are stored in `portal.db`, so they are included in your backups.
The title and the icon are written into the page by the server, so they are right from the first instant
(no flash of the default ones, and they work without JavaScript). Browsers cache website icons stubbornly:
the address changes with every upload, but if a tab still shows the old icon, reload the page or reopen the tab.

**Uploaded images are checked, not trusted.** The file type is decided from the file's own first bytes (not from
its name or what the browser claims). An **SVG** is refused if it contains scripts, event handlers
(`onload=`...), `javascript:` links, `<foreignObject>`, embedded pages or entities. Images are also served with a
`sandbox` Content-Security-Policy, so even a file that slipped through cannot run anything if opened directly.

### The layout and the colours

Every staff member uses the same layout, showing only what their permissions allow:

```
+------------------------------------------------------+
| logo + practice name                Total studies: N |
+----+-------------------------------------------------+
| ⌂  |  Recent studies: the same table as the Search   |
| ⌕  |  page, with the same buttons                    |
| <  |                                                 |
| ☁  |-------------------------------------------------|
| →▯ |  Drag a file to upload it                       |
| ?  |                                                 |
| ⚙  |                                                 |
| ⇥  |                                                 |
+----+-------------------------------------------------+
```

* The **header** shows the logo and the portal name (*General > Branding*) and the **total number of studies**
  in Orthanc.
* The **column of icons** leads to **Home**, **Search** (its **Studies** and **Series** tabs), **Shares**,
  **Uploads**, **Transfers**, **Help**, **Configuration** (administrators) and **Log out**. Each icon names itself
  when the mouse rests on it (or always, under the icon, if you tick *Write the name under each icon*). An icon is
  shown only to users with the matching permission. On a phone the column becomes a bar at the bottom of the
  screen. The buttons of a study or a link are icons too (Weasis, OHIF, Send to..., Share..., Download, Copy link,
  Password, Edit..., Revoke, Refresh), each with a tooltip saying what it does.
* **Home** shows the most recent studies in the same table as the Search page: same columns, same buttons, the
  arrow that opens the series. Cards with big previews can be chosen instead (a click on a card opens the study
  with the same buttons and its series). How many studies, and whether "recent" means *last received by the PACS*
  or *newest study date*, are settings (*Appearance > Home page and icons*). Below them, files and whole folders
  can be **dropped** to upload them; the list and the total refresh when the upload ends.
* **Auto-refresh**: the recent studies and the Transfers page refresh themselves every 30 seconds (the interval
  and each switch are settings). The *Auto-refresh* button next to *Refresh* counts down the seconds to the next
  update (*Auto-refresh · 24 s*, then *refreshing*) and lets each person pause it (*paused*, remembered in their
  browser); *Refresh* starts the countdown again. The countdown waits (*waiting*) while a window is open, while
  the series of a study are unfolded, and while the browser tab is in the background. A running transfer is still followed every 3 seconds.
* **Help** explains how to use the portal, in plain words for staff who are not administrators. It is written
  for the person reading it: only the parts their account can use (no word about uploading for someone who cannot
  upload), only the features switched on (Weasis, OHIF, thumbnails, email invitations...), with the limits of this
  installation (longest link, number of recent studies), and with the buttons drawn in the text as they appear.
* **Uploads** lists every upload of the browser session (newest first) with a progress bar, speed, time left,
  files done, new / already stored / failed and the studies touched. While files are being sent, the Uploads
  icon shows the percentage, so the upload can be followed from any page.

(Earlier versions also had a "normal view" with tabs at the top, chosen per role. It was removed once this layout
had every one of its features; settings saved by those versions keep working, and the `switch_view` permission
they had is simply dropped.)

**Colours.** *Appearance > Colours* forces light or dark (or follows each computer), and replaces the accent,
header, icon column and page background colours. Text on the header and the icon column switches between dark
and white by itself so it stays readable. The colours apply to both views, the login page and the invitation
page that guests see.

What the internet listener serves (**invitation links only**) is deliberately *not* a setting: nothing an
administrator can type into the web interface can open search, upload, send or administration to the internet.
The settings only decide *whether* sharing is on and *how generous* a link may be.

**Moving the ports.** Changing an address re-opens the listener while the program runs. The new address is
opened first; if that fails (port in use, invalid address) nothing changes and the reason is shown. If you
move the intranet port, Settings shows a link to the new address, because your current page was opened on the
old one. In Docker leave the addresses alone: the published ports are fixed.

**Start-up values (the only environment variables that matter).**

| Variable | Meaning |
|---|---|
| `DATABASE_PATH` (default `portal.db`) | SQLite file: users, audit log, transfers **and the saved settings** |
| `ADMIN_USERNAME` / `ADMIN_PASSWORD` | First administrator, created only when there are no users |
| `RESET_SETTINGS=true` | **Recovery switch.** For one start, forget the settings saved from the web and go back to the defaults / `.env` values. Users, audit log and transfers are untouched |
| `LISTENERS_FROM_ENV=true` | The listening addresses always come from `BIND_ADDR` / `REMOTE_BIND_ADDR` and are read-only in *Settings > Network* (always on in the Docker image). See [Changing the ports](#changing-the-ports) |

Everything else in `.env.example` (`ORTHANC_URL`, `BIND_ADDR`, `SESSION_HOURS`...) is only the **initial value**
of a setting, used until an administrator saves the Settings form; afterwards the saved value wins. This keeps
existing deployments working and means you can run with no `.env` at all.

**If you lock yourself out** (wrong port, wrong address): if the saved intranet address cannot be opened at
start-up, the portal falls back to `BIND_ADDR` (default `0.0.0.0:8080`) so you can still sign in and fix it.
If you cannot reach it at all, start once with `RESET_SETTINGS=true`.

### Changing the ports

The defaults are `8080` (intranet, staff portal) and `8081` (internet, invitation links only). If another
program already uses one of them:

| Install | Where to change them | When it applies |
|---|---|---|
| Docker Compose (all three files in `deploy/`) | `INTRANET_PORT` / `INTERNET_PORT` in the `.env` next to `docker-compose.yml` (`DICOM_PORT` too in the full stack) | `docker compose up -d`. Applied on **every** start; the address fields in *Settings > Network* are read-only |
| Bare metal, first start | `BIND_ADDR` / `REMOTE_BIND_ADDR` in `.env` (e.g. `0.0.0.0:9080` / `0.0.0.0:9081`) | First start; afterwards the saved value wins |
| Bare metal, running portal | *Settings > Network* | At once, no restart (if the new port cannot be opened, nothing changes) |
| Bare metal, ports managed in `.env` only | `LISTENERS_FROM_ENV=true` plus `BIND_ADDR` / `REMOTE_BIND_ADDR` | Every start, like Docker |

In Docker the container listens on the **same** port numbers as the server, so the addresses shown in
*Settings* are the real ones, and `network_mode: host` (option D in the compose files) works unchanged. The
image sets `LISTENERS_FROM_ENV=true`, so a port typed in *Settings* can never break the port mapping.

When you change the **internet** port, update the Cloudflare tunnel to match: `portal:<INTERNET_PORT>` for the
tunnel container, `localhost:<port>` for a `cloudflared` running on the server.

> **The Orthanc password is stored in the SQLite file** (it must be usable to log in to Orthanc), exactly like
> it would sit in a `.env`. Protect `portal.db` and its backups accordingly, and use a dedicated, low-privilege
> Orthanc account for the portal.

---

## 5. Users and permissions

Only staff have accounts, and they sign in on the intranet. Every user has a set of **permissions**; guests
with an invitation have no account and no permissions, only their link (section 8).

| Permission | Allows |
|---|---|
| `read` | Search and browse studies and series |
| `visualize` | Open studies in Weasis or OHIF, and see preview thumbnails |
| `upload` | Upload DICOM files / ZIPs |
| `download` | Download studies and series as ZIP |
| `send` | Send studies to remote DICOM nodes, see transfers |
| `share` | **Invite somebody outside to look at a study** (create links), see and revoke their own links |
| `admin` | Manage users, settings, DICOM nodes, branding, read the audit log; see and revoke **everyone's** links |
| `labels` | Put labels on studies and take them off (administrators can too; everyone who can search sees them) |
| `delete` | Delete studies, series and images, when *Settings > Features* allows it (administrators can too) |
| `edit` | Change tags, move studies and series, anonymize, add a series, when allowed (administrators can too) |
| `retrieve` | Search other systems and bring studies in (query / retrieve), when allowed (administrators can too) |
| `worklists` | See, create, change and delete modality worklists, when allowed (administrators can too) |
| `tags` | See every DICOM tag: the **DICOM details** page of a study and its series, the tags of one image (administrators can too) |

Rules: `visualize`, `download`, `send`, `share` and `tags` require `read`. The last active administrator cannot be
removed or disabled, and nobody can delete or demote their own account.

Ready-made roles in the *Settings > Users* screen (they only pre-tick the checkboxes; you can adjust them, and edit the list itself in **Settings > Roles**):

| Role | Permissions |
|---|---|
| Viewer | read, visualize |
| Contributor | read, visualize, upload |
| Exporter | read, visualize, download, send, share |
| Full clinical | read, visualize, upload, download, send, share |
| Administrator | everything |

Changes take effect immediately (permissions are read from the database on every request). Disabling a user
or resetting their password also ends their sessions and Weasis tokens. An administrator who changes their
**own** password keeps the session they are using; every other session of that account is signed out.

> **Limit of `download`.** The permission controls the portal's ZIP download. Anyone on the intranet who may
> *visualize* can still save images from inside Weasis (that is how viewers work). To prevent any export on the
> intranet too, do not grant `visualize`. Note that `share` lets a person hand a study to somebody outside
> (limited by the number of downloads you allow), so grant it as you would `download`.

### Which Orthanc servers an account can use

With several Orthanc servers (section 12, API reference), each account, and each role, can be limited to some of them:
*Settings > Users* (the user form) and *Settings > Security & roles* (each role) offer **All servers** or
**Only these**. For such an account the other servers do not exist: their studies are not found by its
searches, not counted, cannot be opened by ID (404, exactly like an ID that does not exist), and its viewers
never read them. It is checked by the server on every request, like the permissions. Notes:

* **Administrators always use every server** (they could give themselves access anyway).
* A role gives its servers to its users like its permissions (a new account with a role and no servers of its
  own gets the role's).
* A server a role still uses cannot be removed (the save says which one). A removed server leaves the lists of
  the accounts that had it; an account limited to some servers stays limited, it never becomes "all".
* A page that shows one server at a time opens on the default server; an account that may not use it is
  refused there with an explanation, and chooses one of its own servers. Share links keep working whoever made
  them: a link is tied to its server when it is made.

### Accounts limited to the studies of some labels

Like the servers, each account and each role can be limited to **the studies carrying at least one of some
labels** (Orthanc's labels): *Studies this account can see: All studies / Only the studies with one of these
labels* in the user form, *Only studies labelled* in each role. Typical use: a referring vet or a partner clinic
sees only the studies labelled with its name, a department only its own. For such an account:

* its searches only find those studies (a label filter is narrowed to its labels; *Without labels* finds
  nothing), its counts only count them, its *Recently viewed* list only shows them;
* every study, series and image named in a request is checked (opening, series, images, tags, PDF, downloads,
  send, share, copy, labels, notes, thumbnails, delete / modify...): another study answers 404, like an ID that
  does not exist. The viewers (OHIF, Weasis) only read its studies: each DICOMweb / WADO request must name an
  allowed study, and the series and images named must belong to it; a patient's other studies are not listed;
  the whole-slide viewer is not available;
* the **Series** search is not offered (labels belong to studies), and it only sees, puts on and takes off its
  own labels.

Administrators always see every study. Checks are remembered for a minute per person and study; changing an
account's labels, or a label on a study through the portal, takes effect at once (a label changed directly in
Orthanc, within the minute).

**Adding a permission** (e.g. `delete`): add a variant in `src/permissions.rs` (`ALL`, `as_str`,
`description`), then call `user.require(Permission::Delete)?` in the new route and register that route in
`staff_router` of `src/routes/mod.rs`.

---

## 6. Searching, sorting and labels

* **Search** page, with its **Studies** and **Series** tabs; text fields accept DICOM wildcards (`DOE*`, `?`), a
  plain word means "contains", and a value **between double quotes** (`"P-001"`) must match **exactly**. Dates are
  ranges. Newest studies come first (sorted by Orthanc, so paging is exact).
* **Sorting**: click a column title to sort by it (underlined titles), click again for the other direction. Every
  column with a DICOM value can be sorted (patient, IDs, dates, description, physicians, institution...); the
  study date breaks ties. The Series list can be sorted by patient, study date, number, modality, description
  and body part.
* **Choose the columns and the search boxes** in *Settings > Search & labels*: the studies tables (Search and home
  page) can show patient, patient ID, birth date, sex, other patient IDs, study date, description, accession
  number, referring and requesting physician, institution, modalities, series/images and labels, in the order you
  set; the Studies search can offer boxes for the same fields (dates and birth dates as from / to, sex as a list,
  labels as toggles). By default: patient, patient ID, study date, description, modalities, series/images,
  labels; and the boxes patient name, patient ID, study description, modality, study dates and labels.
* **Live search** (*Search while typing*, off by default): the results follow the boxes as they are filled in,
  after a short pause and once a minimum number of letters is typed (3 by default); dates, lists and buttons search
  at once.
* **Quick dates**: *Today*, *Yesterday*, *Last 7 days*, *Last 30 days* and *Any date* fill the two study-date
  boxes and search at once.
* **Endless lists** (off by default): instead of Previous / Next, the next 25 results are loaded when you scroll
  to the end of the list (a *Load more* button does the same).
* **All the studies of a patient**: the person icon on a study (or a series) opens the Search page with that
  exact Patient ID.
* **Links to a search**: the address of the Search page follows its filters and sort, so it can be bookmarked,
  and *Copy link* (next to the title) copies it. Another program can open the portal on a search the same way:
  `/?patient_id=P-001`, `/?study_uid=1.2.840...`, `/?labels=urgent&sort=patient&dir=asc`, `/?search=series&body_part=KNEE`
  (the names are those of the API below). After signing in, the search opens; a filter that has no box among those
  chosen in Settings gets one, so it is never hidden.
* **Labels** (Orthanc's own labels): short words such as `urgent`, `insurance` or `teaching`, shown in a column and
  in the study window. Anyone who can search sees them and filters by them: one toggle per label with its number of
  studies, several at once (any or all of them), or *Without labels*. Staff with the **`labels` permission** (and
  administrators) put them on and take them off with the tag icon of a study. *Settings > Search & labels* can
  restrict the labels to a fixed list and switch off the counts (one count per label for Orthanc). Every change is
  in the audit log.
* **Modality** is a row of toggle buttons, by default **CT, MR, US, RX, MG, XA, RF, NM, PT**. Several can be
  active at once (CT *or* US) and the list refreshes immediately. **RX** means X-ray, which DICOM splits into
  `CR` and `DX`, so it selects both. The **Other codes** box next to them accepts any other code (`SR`,
  `ES`...) and is always shown.
* An administrator arranges the buttons in *Settings > Search & labels > Modality buttons*: move them up or down,
  hide the ones nobody uses (they stay in the list, ready to be shown again), change a label, its DICOM codes
  or its description, add new ones or restore the defaults. A preview shows the row as users will see it;
  the change reaches everybody as soon as it is saved.
* The Series search offers patient name, patient ID, series description, modality, body part and study dates.
  The accession number is not shown or searched unless an administrator adds its column or box.
* Under the hood the codes become a DICOM "any of" list: `ModalitiesInStudy = "CT\CR\DX"`. The API accepts
  `?modality=ct,rx` (case-insensitive, `RX` expands to `CR,DX`).
* The studies table shows a **preview thumbnail**, modality badges, the number of series/images, and expands
  to list each study's series (each with its own thumbnail). The Series tab shows thumbnails too.

### Preview thumbnails

* **Which image?** A series shows its **middle image** (the first and last slices of a CT/MR are often nearly
  empty). A study shows the middle image of its **largest picture series**; series without pixel data (reports,
  presentation states, RT structures...) are skipped, and the next best series is tried if one cannot be decoded.
  Series that have nothing to show get a placeholder with their modality.
* **Cheap for Orthanc.** The portal asks Orthanc for a small JPEG (`/instances/{id}/rendered?width=...`), so a few
  KB travel instead of the full image. At most 4 are produced at once, and the browser only requests the
  thumbnails that scroll into view.
* **Privacy.** A thumbnail is an image of the patient, so it needs the **`visualize`** permission (users who can
  only `read` see the lists without pictures). They exist only on the intranet. Thumbnails are
  remembered only **in memory** (portal cache + the open page) and are sent with `Cache-Control: no-store`: they
  are never written to the browser's disk cache and are freed when the user signs out.
* **Settings.** *Settings > Viewers and uploads* switches thumbnails on/off for everybody and sets the memory
  cache size (default 64 MB; 0 = no cache). Both apply immediately.

---

## 7. Viewing: Weasis and OHIF

Each study has a **Weasis** and an **OHIF** button (they need the `visualize` permission). An administrator
can hide either one in *Settings > General > Viewers and uploads*: *Show the Weasis button* (when it is off
the server also refuses to create Weasis links) and *Show the OHIF button* (automatic = when Orthanc has the
OHIF plugin, always, never). Guests only get OHIF, for their one study (section 8).

**OHIF (browser, nothing to install).** Opens `/ohif/viewer?StudyInstanceUIDs=<uid>` in a new tab. The
portal relays Orthanc's OHIF plugin and the DICOMweb data it reads. OHIF runs inside the portal's own
origin, so it authenticates with the session cookie (the staff session, or the guest's invitation session).
Only the OHIF pages get a more permissive Content-Security-Policy (OHIF needs WebAssembly decoders, web
workers and inline styles); the rest of the portal keeps a strict one.

**Weasis (desktop, staff only).** Install [Weasis](https://weasis.org) on the workstation (its installers
register the `weasis://` link handler). The portal creates a short-lived token and a link of this form (shown
decoded):

```
weasis://$dicom:rs --url "http://10.0.0.5:8080/dicom-web" -r "studyUID=1.2.840..." -H "Authorization: Bearer <token>"
```

Weasis then reads `/dicom-web/...` on the portal with that token. The address inside the link is the one the
user is currently using (or *Settings > Network > Public address of the portal*). It opens the **whole study**.
Weasis saves the images on the workstation, which is why it is **never** offered to guests: its link route does
not exist on the internet listener, and a Weasis token is ignored there.

**The read-only proxy.** `/dicom-web/*`, `/wado` and `/ohif/*` are forwarded to Orthanc with **GET only**,
after checking the staff session or token (and the `visualize` permission), or the guest's invitation session.
Paths are validated (no `..`), cookies and tokens are never sent to Orthanc, and patient data is marked
non-cacheable.

**What this does not do.** OHIF has to receive the pixel data to draw it, so the images do reach a guest's
browser memory, and the viewer has its own screenshot tools. The measures in section 8 stop *casual* leakage
(no loose DICOM files, no desktop viewer cache, counted downloads); they cannot stop a determined person who
is allowed to look at an image from copying what is on their screen. For stricter needs combine them with short
link lifetimes, 0 downloads, and the audit log.

---

## 8. Sharing a study with somebody outside (invitation links)

The internet side of the portal works **only by invitation**: there are no outside accounts, no search and no
list of studies. Each invitation opens **one study**.

**Set-up (once, by an administrator).** *Settings > Share links*: type the **public address** the tunnel
serves, for example `https://pacs.example.com`. Until it is set, *Share...* explains that sharing is not set up.
The same section holds the default validity (**48 hours**) and default number of downloads (**1**), and the
maximums nobody can exceed (720 hours, 20 downloads). Make sure the Cloudflare Tunnel points to port `8081`
(section 10).

**Creating an invitation (staff with the `share` permission, on the intranet).**

1. **Search** (or the home page), **Share...** on the study.
2. Choose **how long** the link works, in **days, hours and minutes** (default 2 days; at most the maximum of
   Settings, 30 days by default), **how many ZIP downloads** it allows (default 1; **0 = online viewing only**)
   and, if you wish, a note for your own records (for example "Dr. Smith, second opinion"). Optionally tick
   **Send the invitation by email** (see below).
3. **Create link and password.** You get the **link** (`https://pacs.example.com/s/<48 random characters>`) and a
   generated **password** (`K7QX-M2PD-9RHW`: 12 characters without look-alikes such as `0/O` or `1/I/L`). Both
   have copy buttons. Send the password by a different channel than the link (a phone call, an SMS).
4. The **Shares** page lists the invitations (yours; administrators see everyone's) with the study, who made
   it, time left, downloads left, how often it was opened, its status (active / expired / revoked) and
   **Copy link**, **Password**, **Edit** and **Revoke** buttons. Revoking cuts off a guest who is looking at the
   study at that very moment.
5. **Edit** changes a link that was not revoked: how many hours it still works (counted from now; this also
   brings an **expired** link back), how many **downloads are left** from now on, the note, and optionally a
   **new password** (the old one stops working at once and whoever is using the link must type the new one).
   Only the link's creator or an administrator; the same limits as for a new link; recorded in the audit log.
   A revoked link cannot be changed: create a new one.

**Sending the invitation by email (optional).** Once an administrator has set up a mail server in *Settings >
Network & sharing > Email* (and checked it with **Send a test email**), the Share and Edit windows offer **Send
the invitation by email**: one or several addresses (separated by commas) and an optional message. The portal
sends a plain-text email with the link, how long it works, how many downloads are allowed, the message, and the
text of Settings > Email (your address, phone...). **The password is left out** unless **Include the password in
the email** is ticked: the email then says the password will be given separately, which is safer (whoever can
read the email could otherwise open the study). The addresses are checked before the link is created or
changed; if the mail server then fails, the link is kept and the window says why the email was not sent. Every
email is recorded in the audit log (`share_emailed`, with or without the password). Without a mail server
nothing is ever sent and the windows say how to set one up.

**The password in a separate email** (*Settings > Share links > Send the password in a separate email*, off by
default, for every link of the portal). When staff include the password, the invitation of a share or upload
link goes out as **two emails**: the first with the link (it says the password follows), the second with the
password and **without the link**, so one intercepted or misdirected email alone does not open the study. The
second is only sent when the first was; the window says what happened to each (`email.password_email:
{ sent, error? }` in the API), and both are in the audit log (`share_password_emailed`,
`upload_link_password_emailed`). Each counts towards the hourly email limit. Giving the password by phone or
text message is still the safest.

**Email through Microsoft 365 (OAuth 2.0).** Microsoft 365 / Exchange Online no longer accepts a user name and
password for sending mail (SMTP), so the portal signs in with **OAuth 2.0** instead: an app registered in your
Microsoft Entra ID gets a token with its client secret (no person signs in) and sends as one mailbox, with the
`SMTP.SendAsApp` permission. Set it up once (a Microsoft 365 administrator):

1. **Microsoft Entra admin center > App registrations > New registration**: a name (e.g. *Orthanc Portal*),
   *Accounts in this organizational directory only*, no redirect address. On its **Overview**, note the
   **Application (client) ID** and the **Directory (tenant) ID**.
2. **API permissions > Add a permission > APIs my organization uses > Office 365 Exchange Online >
   Application permissions > `SMTP.SendAsApp`**, then **Grant admin consent**.
3. **Certificates & secrets > New client secret**: copy its **Value** (shown once; not the *Secret ID*). Secrets
   expire (at most 24 months): put the new one in the portal before the old one ends.
4. Let the app use the mailbox, in **Exchange Online PowerShell**. `<object-id>` is the **Object ID** of the app
   under **Enterprise applications** (not the one under App registrations):
   ```powershell
   Connect-ExchangeOnline
   New-ServicePrincipal -AppId <client-id> -ObjectId <object-id> -DisplayName "Orthanc Portal"
   Add-MailboxPermission -Identity pacs@example.com -User <object-id> -AccessRights FullAccess
   Set-CASMailbox -Identity pacs@example.com -SmtpClientAuthenticationDisabled $false
   ```
   A shared mailbox (no licence) is fine. The last line switches on SMTP sign-in for that mailbox, which many
   organisations switch off by default.
5. In the portal, **Settings > Network & sharing > Email**: *Sign-in to the mail server* = **Microsoft 365**
   (this fills in `smtp.office365.com`, port 587, STARTTLS), the **mailbox** (e.g. `pacs@example.com`), the
   tenant ID, the client ID and the client secret, and as **sender** that same mailbox (e.g.
   `Chalklands PACS <pacs@example.com>`). Save, then **Send a test email**.

The server needs to reach `login.microsoftonline.com` (HTTPS, 443) and `smtp.office365.com` (587). Tokens are
kept in memory and renewed before they expire (about every hour). When something is wrong, the test email says
what: a wrong client ID or tenant, a secret that is wrong (its Secret ID instead of its Value) or expired, a
missing permission or mailbox access, SMTP sign-in switched off, or a sender the mailbox may not send as. For a
national cloud (e.g. GCC High), fill in the advanced *Token address* and *Scope*.

**Seeing a password again.** The guest lost the password, or you did not write it down? **Password** in the
Shares list shows it again: only to the person who created the link or an administrator, only while the link
is active, and **every time is recorded in the audit log** (`share_password_shown`). To make this possible the
portal keeps a copy of each password in its database (the file is readable only by the portal's own account),
erased as soon as the link is revoked, or 30 days after it expires (until then it can be extended with the same
password). Links created before this existed have no copy (only a one-way hash of their password was ever
stored): for those, **Password** offers to give the link a new password, which is kept from then on. An administrator who prefers passwords to be shown only once
unticks *Let staff see a link's password again* in *Settings > Share links*: every copy kept so far is erased
at once, and from then on only the Argon2 hash is stored.

**What the guest sees.** They open the link, a plain page asks for the password (capital letters, spaces and
dashes do not matter). With the right one they get a single simple page:

* the study details (patient, date, description, modalities) and its **series** (number, modality, description,
  body part, image count);
* **View online** (opens the study in OHIF in a new tab) and **Download (ZIP)**;
* **"This link expires in 1 d 23 h 14 min"** counting down (the server's clock is used, so a wrong clock on the
  guest's computer changes nothing) and **"Downloads left: 1 of 1"**.

**The rules.**

| Rule | Detail |
|---|---|
| Time | The link works until it expires (default 48 h). After that **everything stops**: viewing, details, download. |
| Downloads | Each ZIP download that starts uses one of the allowed ones (default 1). The count is a single atomic database update, so simultaneous clicks cannot get more than the limit. If Orthanc cannot even start the ZIP, the download is given back. |
| Running out of downloads | **Does not stop online viewing**: the guest keeps the viewer until the time expires. Only expiry or revoking stop it. |
| One study only | The viewer's data requests are checked against the shared study's *StudyInstanceUID*: searches must be narrowed to it, other studies are refused, and the portal **never hands out whole DICOM files** (a whole study, series or instance, or WADO-URI without a picture format) through the viewer address, because that would get around the download limit. The viewer only gets what it needs: searches, metadata, pixel frames, rendered pictures. The one way to receive the files is the counted ZIP. |
| Guessing | The link has 192 random bits and the password about 59, stored only as an **Argon2 hash**. Wrong passwords are throttled **per link** (5 failures lock that link for a few minutes) and **per address**; the figures follow *Settings > Sessions and sign-in security*. Unknown and wrong are answered the same way. |
| Session | A correct password gives a cookie (`HttpOnly`, `SameSite=Lax`, at most 12 hours, never longer than the link). Every request re-checks the link in the database, so expiry and revoking act immediately. |
| Records | The audit log records *share_created*, *share_unlock*, *share_unlock_failed*, *share_download* and *share_revoked* (never the password). |

**Honest limits.** An invitation is not an identity check: whoever has both the link and the password can
open it while it is valid. Keep lifetimes short, send the two parts separately, and use **0 downloads** when
viewing is enough. A guest who may look at an image can still photograph the screen. Expired and revoked
links stay in the list (and in the database) until the audit retention setting removes them.

---

## 9. Sending a study to a remote DICOM node

Orthanc calls the remote systems it can talk to **DICOM modalities**. Administrators manage them in the
portal's **Settings > DICOM nodes** tab: *Add node* (name, AE title, host, port and an optional **description**
such as "Radiology information system"), *Edit*, *Delete*, and **Test** (a DICOM ping, C-ECHO). Orthanc only
knows the short name ("ris"): the description is kept by the portal and shown to the staff in the Send dialog and
on the Transfers page. The portal stores them in Orthanc itself through its REST API; they survive an Orthanc restart
only if Orthanc runs with `"DicomModalitiesInDatabase": true` (set in `deploy/orthanc.json`). You can also keep
declaring them in Orthanc's `DicomModalities`. Do not forget to declare Orthanc's AE title and address on the
other side.

1. On the **Search** page (or the home page), click **Send to...** on a study, pick the destination, **Send study**.
   To send **one series only** (a report, the series a colleague asked for), use **Send to...** on that series:
   in the list of the study's series, or on the Series search. Only its images are sent; the Transfers page shows
   it as *patient | date | study > modality series*.
2. The portal asks Orthanc to run a C-STORE job (`POST /modalities/{alias}/store` with
   `"Synchronous": false`), stores the job id and answers immediately.
3. The **Transfers** page shows each transfer with the live Orthanc job
   state (Pending / Running / Success / Failure) and its **progress**: a bar with the percentage, how many images
   were sent out of how many, how long it has been running and about how long is left, refreshing every 3 seconds
   while a job is active. Once finished: "120 images sent in 2 min" (or "Retrieved" for a study brought in from another system), or why it failed and how many images could not
   be sent (kept by the portal, so it is still shown after Orthanc forgets the job). Resting the mouse on a
   destination shows its description, AE title and address. Users see their own transfers; administrators see
   everyone's.

Needs the `send` permission. Destinations with `"AllowStore": false` are not offered. Every transfer is
written to the audit log.

---

## 9b. Optional features

Everything below is switched on or off in **Settings > Features** (the formats in *Appearance*, labels in
*Search & labels*). What changes the archive is **off** until an administrator switches it on, needs its own
permission (administrators may always) and is written to the audit log. The server enforces every switch and
permission: hiding a button is only the visible part.

| Feature | Default | What it does |
|---|---|---|
| **Labels** | on | Off = no Labels column, filter, button or Help section (the labels stay in Orthanc, label filters in old links are ignored) |
| **Several studies at once** | on | A tick box on each study (and *select all*): **Open together** (OHIF / Stone), **Download** in one ZIP (or with DICOMDIR), **Send** (one transfer each), **Share** with one link, **Labels** (put on / take off), **Delete**: whatever the person may do |
| **Images, DICOM tags, PDF reports** | on | An *Images* button on each series: the list of images, a picture of each, every DICOM tag (sequences included, with a filter); a *PDF report* button on studies with a DOC series |
| **Download one image** | on | One DICOM file (`download` permission) |
| **NIfTI** | off | A series as one `.nii.gz` volume (needs Orthanc's neuro plugin) |
| **Name of downloaded ZIPs** | `{patient_id}_{study_date}_{id}` | With `{patient_id}`, `{patient_name}`, `{study_date}`, `{description}`, `{accession}`, `{modality}`, `{id}` |
| **Delete** | off | Studies, series and images, after a confirmation (`delete`) |
| **Recycle bin** | 30 days | A deleted study or series is first saved as Orthanc's ZIP in the portal's data folder (`recycle/`, next to the database), then deleted; if the copy cannot be made, nothing is deleted. **Configuration > Recycle bin** lists them (patient, study, who, when, size) to **Restore** (the ZIP goes back to the same Orthanc server, with the same UIDs; the study gets its labels back) or **Delete for good**; after the number of days they are deleted for good. 0 = deleting is final. Single images are never kept. Mind the disk space: the copies take as much room as the studies |
| **Retention** | off | Once a day, the studies older than *N years* (by their study date), on every server, are deleted through the recycle bin, except those with the label *keep* (configurable). *Configuration > Recycle bin* shows how many and which ones before you switch it on, and *Apply now* runs it at once; each study deleted is in the audit log (`retention_deleted`) |
| **Notes on studies** | on | A *Notes* button on each study (with the number of notes): free text for the staff, with author and time. A change is a new version (the earlier one stays in the history), a deletion is marked (it stays in the history too); only the author or an administrator changes or deletes a note. Kept in the portal's database by StudyInstanceUID, checked like the study, written in the audit log with the patient |
| **Export CSV** | on | *Export CSV* on the Studies search: every study the search finds (up to 5000; with several servers, the first ones), with patient, dates, description, modalities, counts, labels, notes and UID; cells that a spreadsheet would read as a formula are neutralised (`download`, audited as `search_exported`) |
| **Modify** | off | Change patient / study / series tags (a fixed list, values checked), keeping the DICOM UIDs or not; **move** a study to another patient, a series to another study or to a new one (`edit`). Orthanc rewrites the files in a background job; the portal follows it and refreshes the lists |
| **Anonymize** | off | A study or series, with a chosen (or generated) name and ID, keeping the original or not (`edit`) |
| **Add a series** | off | PDF files (one report each, modality DOC) or PNG / JPEG pictures (one series, modality OT) added to a study through `/tools/create-dicom` (`edit`) |
| **More viewers** | automatic | A *More viewers* menu next to OHIF: the **OHIF modes** chosen (MPR, 3D volume, TMTV, segmentation, microscopy), the **Stone Web Viewer**, **VolView** (opens a counted download of the study, so it needs `download`), a **MedDream** address of your own, and the **whole-slide viewer** on microscopy (SM) series. Each plugin viewer is offered when Orthanc has the plugin (or always / never) and is reached through the portal like OHIF, for staff only |
| **One link for several studies** | on | *Share* on ticked studies: one link and one password; the guest sees each study, can open them all together, and each study downloaded uses one download |
| **Send to Orthanc peers / DICOMweb servers** | off | The `OrthancPeers` and `DicomWeb.Servers` of Orthanc's configuration join the DICOM nodes in *Send to...* (their address is shown, never their account); transfers show on the Transfers page as usual |
| **Query / retrieve** | off | A **Retrieve** page (`retrieve`): search a DICOM node (C-FIND) or a DICOMweb server (QIDO-RS) by name, ID, accession number, description, modality and dates; studies already here say so and open at once; **Retrieve** brings one in (C-MOVE, or WADO-RS) and shows it on the Transfers page, with *Open the study* when it is done. The node must know Orthanc's AE title for C-MOVE |
| **Worklists** | off | A **Worklists** page (`worklists`): the examinations the scanners see (patient, modality, date and time, description, station, accession number); add, change, delete. Needs Orthanc 1.12.10+ and its worklists plugin with `"SaveInOrthancDatabase": true` (its REST API has no "edit": a change deletes the worklist and creates it again) |
| **Jobs page** | on | *Configuration > Jobs*, see section 4 |
| **System page** | on | *Configuration > System*, see section 4 |
| **Read Orthanc's REST API** | off | On the System page: GET only, addresses checked (no `..`, no files, archives or pictures), each read audited |
| **Language, dates, names, custom CSS** | English, 17-05-2024, DOE, JOHN, none | *Appearance > Language, dates, names and style*; see [Languages](#languages-english-and-spanish) |
| **Upload links** | off | People outside send studies in (section 9c) |
| **Patient CD / USB** | on | DICOMDIR + a page for the patient + an optional portable viewer (section 9c) |
| **Statistics page** | on | *Configuration > Statistics* (section 9c) |

Not included on purpose: an "inbox" processing page, administrator-defined custom buttons and single sign-on.

---

## 9c. Two-step sign-in, upload links, auto-forward, patient CDs, backups, statistics

Every feature of this section has its own switch, enforced by the server (switching one off also stops what was
already under way: a sender signed in to an upload link, notices asked for earlier, the forwarding of new
studies). What exists is kept, so switching it on again picks up where it was.

| Feature | Switch (Settings tab) | Default |
|---|---|---|
| Two-step sign-in | *Two-step sign-in*: off / optional / required (Security & roles) | off |
| Changing one's own password and email | *Let each person change their own password and email address* (Security & roles) | on |
| Every study of a patient in one link (Shares page) | *Offer "Every study of a patient"* (Network & sharing; also needs *One link for several studies*) | on |
| Every study with a label in one link (Shares page) | *Offer "Every study with a label"* (Network & sharing; also needs labels and *One link for several studies*) | on |
| Anonymized copies | *Offer "Share an anonymized copy"* (Network & sharing) | on |
| Notifications of links (share and upload links) | *Offer "Email me..."* (Network & sharing; also needs a mail server) | on |
| QR codes of links | *QR codes of the links* (Network & sharing) | on |
| Upload links | *Upload links* (Features) | off |
| Auto-forward | *Apply the rules below* (Auto-forward), and each rule's own *On* | off |
| Patient CD / USB | *Patient CD / USB in the download menus* (Features) | on |
| Backups | *Backups* (Backups); automatic ones also need the folder | on (no folder) |
| Statistics | *Configuration > Statistics* (Features) | on |
| Recently viewed | *Show "Recently viewed"* (Appearance) | on |

### Two-step sign-in (optional)

*Settings > Security & roles > Two-step sign-in*: **off** (the default), **optional** (each person switches it on
in **My account**) or **required** (an account without it sets it up at its next sign-in, before any session
exists). It is the standard TOTP of every authenticator app (Microsoft / Google Authenticator, FreeOTP,
1Password...): the portal shows a QR code (and the key to type by hand), the first code confirms it, and the person
receives **ten one-time recovery codes** for a lost phone (only their SHA-256 is stored).

* At sign-in the password is checked first; the answer is then only a 5-minute ticket, and
  `POST /api/login/two-factor` with the code opens the session. A code works **once** (the time step used is
  stored); wrong codes are throttled like passwords.
* Setting it up, switching it off and asking for new recovery codes all ask for the password again.
* Switching it on ends the account's other sessions (and Weasis links), as a password change does: a session
  opened with the password alone, perhaps by someone else, does not outlive it.
* Lost phone and recovery codes: an administrator ticks *Reset the two-step sign-in* in *Users > Edit*.
* Switching the setting back to *off* stops asking for codes; what people set up is kept for later.

**My account** (the person icon, for everybody): change one's own password (the other sessions end), set one's
email address (used for link notifications), manage two-step sign-in.

### More for share links

The **Share** button of a study stays short (how long, how many downloads, a note, email). The less common
options are folded under **More options**, and sharing several studies at once lives on the **Shares** page
(each switchable in *Settings > Network & sharing > Share links*):

* **Shares > New share...**: **every study of a patient** (type the patient ID) or **every study with a
  label** (choose it), in one link. The window lists exactly which studies will be shared before anything is
  created, then continues as for one study, with every option shown. Both need *One link for several
  studies*; the label needs labels switched on. The server finds the studies itself (a label: every study that
  has it at that moment), at most 50 per link.
* **Share an anonymized copy**: Orthanc makes a copy with the patient renamed `ANONYMOUS` / `ANON-<code>` (labelled
  `shared-anonymized`) and the link shows the copy. The copy is deleted when the link is revoked, or 30 days after
  it expires (until then the link can still be extended); after that the link cannot come back.
* **Email me when the link is opened or downloaded**: needs a mail server and an email address on the account.
  The notice is sent once for the first opening and once per download; it names the link (`#12` and your note),
  never the patient.
* A **QR code** of the link in the result and in the Shares list (to print on a handout; it never contains the
  password).

### Upload links: people outside send studies in

*Settings > Features > Upload links* (off by default). People with the `share` **and** `upload` permissions get
**Shares > Upload links > New upload link**: a link `https://<public address>/u/<code>` and a generated password,
for a time, a total size (default and maximum in Settings) and an Orthanc **label** for what arrives (default
`received`). The person opens it on the internet side, types the password and drops files or a whole CD folder.

* They **see nothing** of the archive: each answer is only "accepted", "not a DICOM file" (a CD's viewer
  program and other files are skipped and counted) or "already in the archive".
* They can **never add images to a study already in the archive**: the portal reads the StudyInstanceUID from the
  start of each file *before* Orthanc sees it, and refuses the file unless that study is new or came in through the
  same link (Orthanc would otherwise file the images under the existing study). So only plain DICOM files are
  accepted (DICOM Part 10, explicit or implicit VR little endian: practically every file of a CD); **ZIP archives
  are refused**, since their contents cannot be checked first. Each refusal is in the audit log
  (`upload_link_refused`). Their cookie (`upload_session`) is separate from invitation
  cookies and opens no study or viewer.
* The size is reserved atomically before each file; the per-file limit is the upload limit of Settings.
* The list shows files, size and studies received; *Studies* lists them; *Edit* gives more time or a bigger
  limit; *Revoke* stops the sender at once. Optional email to the creator when files arrive (at most one per
  quarter of an hour).

### Auto-forward rules

*Settings > Auto-forward*: rules such as "every CT sent by `SCAN*` goes to the reporting workstation". Conditions
(all optional): modalities (any of; `RX` = CR + DX), the calling AE title (`*` / `?` wildcards), text in the
institution or the study description, labels (any of: those the study has when it is complete). A rule **sends the
study on**, **emails** a list of addresses (*Notify by email*, up to 10), or both. The destination is any *Send
to...* destination (DICOM node, Orthanc peer, DICOMweb server). The portal reads Orthanc's `/changes` every 15 seconds and forwards a study when Orthanc
reports it **stable** (Orthanc's `StableAge`). Its position is kept in the database: a restart repeats nothing and
misses nothing; switching the rules on starts from that moment. Each transfer appears on the Transfers page as
sent by `auto: <rule>`. A study that receives more images later becomes stable again and is sent again.

The email ("CT from Riverside", "a study labelled `urgent`") goes through the mail server of *Settings > Email*,
**once per study and rule** (a study that becomes stable again is not announced twice), in the portal's language.
Like the link notices it **never names the patient**: it gives the modalities, institution, description, study
date, accession number, sending AE title and labels, and a link to the study (`/?study_uid=...`) when *Public
address of the portal* is set (*Settings > Network & sharing*). Each email is in the audit log (`auto_notified`,
or `auto_notify_failed` with the mail server's answer).

### Patient CD / USB export

*Download > Patient CD / USB* (on a study, or on ticked studies; `download` permission, *Settings > Features*): a
ZIP to unpack onto a CD, DVD or USB stick with Orthanc's DICOMDIR and images (copied as they are), a
`README.html` for the patient (who, which studies, how to view them; no script) and the viewer chosen in
*Settings > Features > Viewer on the patient CDs*. The archive is assembled in `<folder of the database>/exports`
and deleted once downloaded; at most two are prepared at a time.

**Weasis on the CD (the default viewer).** [Weasis](https://weasis.org) is a free DICOM viewer (EPL-2.0 OR
Apache-2.0). The portal downloads it once, about 66 MB, from the portal's GitHub (the pre-release
`weasis-cd-viewer-4.8.1`: the files of the official Weasis 4.8.1 Windows installer, unmodified, with Weasis'
licences and a notice in `viewer/LICENSES/`), checks its SHA-256, and keeps it **compressed** in
`<folder of the database>/cd-viewer/` until a CD is made: its entries are copied into each CD as they are.
*Settings > Features* shows whether it is there, with **Download Weasis now**; *Download Weasis automatically when it
is missing* (on by default) fetches it at start-up and when a CD is made without it. Without internet, download
the file on another computer and copy it into that folder (the page shows the address and the folder).

Each CD then has `viewer\` (Weasis), `Autorun.inf` and `RUN.bat` (the patient double-clicks it: Windows ignores
`Autorun.inf` on USB sticks), and the patient's page says how to start it. Weasis opens the images of that CD
(several studies on one CD open together) and runs on Windows 10 or later, 64-bit; on other computers any DICOM
viewer opens the DICOMDIR. Settings:

* **Weasis on the CD opens only that CD** (on by default): the parts of Weasis that send, query / retrieve and
  write CDs are not loaded at all, import and export are hidden, it keeps its preferences apart from a Weasis
  already on the computer and uses a control port of its own. Dropping files on its window cannot be blocked.
* **Name of the viewer on the CDs**: shown in Weasis' window and menus and as the disc's name (default: the
  portal's name followed by "viewer").
* **Logo of the CD viewer**: the start screen of Weasis (PNG, JPEG or GIF); without one, the portal's logo when it
  is in one of those formats, otherwise Weasis' own.

Only configuration files are added to Weasis (`viewer/app/conf/portal-cd.json` and `viewer/app/Weasis.cfg`); no
program file of Weasis is changed, and its credits stay. Checked with the real Weasis 4.8.1 from an unpacked CD
with two studies: both opened, the window bore the chosen name, and the send, query / retrieve and CD writer parts
were not installed.

**Another viewer**: choose *The viewer in a folder of my own* and give the folder: every file of it goes on the CD.
In Docker mount it read-only, e.g. `- ./cd-viewer:/cd-viewer:ro`, and enter `/cd-viewer` (or set `CD_VIEWER_DIR`
before the first start).

### Backups of the portal's database

*Settings > Backups*: a folder (`BACKUP_DIR` seeds it at the first start), every N hours (24) and how many to keep
(7). Files are `portal-backup-YYYYMMDD-HHMMSS.db`, made with SQLite's `VACUUM INTO` (consistent while the portal
runs, readable by their owner only). *Back up now* and *Download a copy now* (nothing kept on the server) are
there too; each is in the audit log. They contain password hashes and the Orthanc / mail server passwords. **To
restore**: stop the portal, replace the database file (`DATABASE_PATH`, `/data/portal.db` in Docker) with the copy,
start it. In Docker use a host folder, e.g. `- /srv/backups/portal:/backups` and `/backups`.

### Statistics

*Configuration > Statistics* (administrators): the size of the archive, studies per month for 12 months (by study
date, in total and for each modality button, counted by Orthanc), share links created / opened / downloaded,
upload links and the studies received, transfers, sign-ins, patient CD exports, and who uploads, shares and
downloads most (90 days). Activity comes from the audit log, so it only goes back as far as its retention.
Counted again at most every 10 minutes (*Count again* forces it).

### Recently viewed

The home page shows each person's own **Recently viewed** studies (opened in a viewer, in the study window, or
their series unfolded): 8 by default, up to 30 (*Settings > Appearance*). Nobody else, administrators included,
can read someone's list; *Clear the list* empties it.

---

## 10. Cloudflare Tunnel

The tunnel makes an **outbound** connection from your server to Cloudflare: no port forwarding, and
Cloudflare provides HTTPS.

1. Cloudflare dashboard, **Zero Trust**, **Networks**, **Tunnels**: create a tunnel (type *Cloudflared*).
2. Copy its **token** into `TUNNEL_TOKEN` (options A and B, Docker Compose), or follow
   `deploy/cloudflared-config.yml` for a locally-managed tunnel running on the host (option C).
   The token is a long string (about 180 characters or more) that starts with `eyJ`: it is the part after
   `--token` in the install command the dashboard shows (tunnel > *Edit* > install connector), or the
   output of `cloudflared tunnel token <tunnel-name>`. It is **not** the tunnel ID (a UUID such as
   `1a2b3c4d-...`); with the ID, cloudflared stops with *"Provided Tunnel token is not valid"*.
3. Add a **public hostname** (e.g. `pacs.example.com`) with service **HTTP** pointing to the **internet
   port**: `portal:8081` (`localhost:8081` when cloudflared runs on the host). **Not 8080.**
4. In the portal, **Settings > Share links**, type that address (`https://pacs.example.com`) as the public
   address of the share links.
5. Share a study from the intranet and open the link from outside. Staff keep using `http://<server>:8080`.

Things to know:

* **Never publish port 8080 to the internet.** Even if you did, requests with Cloudflare headers are refused
  there, but the correct setup is to expose only 8081 (docker-compose does this).
* **Cloudflare Access** (an extra login in front of everything) is optional and **not** a good fit here:
  your guests are people you invite, who have no account to log in with. The link plus its password is the
  access control. Use Access only if all your guests can be given an Access identity.
* **Large images through the tunnel.** Streaming multi-hundred-MB studies to a remote viewer works, but a
  slow internet link is the limit; the intranet is faster for big CT/MR series.
* Consider a Cloudflare rate-limiting rule on `/api/share/*/unlock` as a second layer against password
  guessing (the portal already throttles per link and per address).

---

## 11. Security summary

Built in:

* **Intranet/internet separation** by listener *and* by Cloudflare headers (section 1): the internet port has
  no login, search, upload, send, share or admin routes at all, and the staff port refuses Cloudflare traffic.
* **Invitation links** (section 8): unguessable link + generated password (checked against an Argon2 hash; a
  copy is kept to show it again to its creator or an administrator while the link is active, audited, erased
  when the link ends, and can be switched off so it is shown only once), throttled
  per link and per address, confined to one study, no whole DICOM files through the viewer address, atomic
  download counter. The confinement does not trust the UIDs written in a request: every series and image a
  guest's viewer names is **checked with Orthanc to belong to the shared study** (one question per series, remembered for 10 minutes),
  and parameter names written in disguise (`StudyInstance%55ID`) are refused, expiry and revocation checked on every request, own cookie separate from staff sessions.
* **Email invitations** (optional): plain text only; recipient addresses are parsed strictly (no header injection);
  at most 10 recipients per invitation and **30 per staff member per hour** (a stolen account cannot use the
  practice's mail server for spam); the mail server password is write-only and is **never sent without
  encryption** (signing in requires STARTTLS or TLS); every email is in the audit log.
* Passwords hashed with **Argon2**; sign-in takes the same time for unknown users (no user enumeration).
* Temporary lock after repeated failed logins, **per account and per address**: a single address that fails
  4 times more often than the per-account limit is locked too, so it cannot try thousands of different names
  (the defaults are 5 per account / 20 per address, 5 minutes; both follow the Settings).
* Login input is checked before anything is hashed, stored or logged: user names are 1-64 characters from a
  small alphabet, passwords at most 1024. Password hashing (Argon2 uses ~19 MB of memory each) runs at most 4 at
  a time, so a flood of logins cannot exhaust the server's memory.
* At most 20 simultaneous sessions per user (the oldest are dropped); Weasis links reuse the user's current
  token instead of creating a new one per click.
* The DICOMweb proxy relays only `studies`, `series` and `instances`. The plugin's other resources (such as
  queries to *other* DICOMweb servers configured in Orthanc) are not reachable through the portal.
* Every answer carries `Permissions-Policy`; JSON answers are `no-store`; HSTS is sent when the portal is
  reached over HTTPS. `portal.db` is created readable by its owner only (mode 600).
* Administrators' changes are serialised, so two of them working at the same instant cannot overwrite each
  other's settings, or both remove the last administrators.
* Session cookie `HttpOnly`, `SameSite=Lax`, `Secure` automatically over HTTPS.
* **CSRF** protection: every POST/PUT/DELETE must carry `X-Requested-With: portal`, which cross-site pages
  cannot add. On top of that, the data addresses (`/api/...`, `/dicom-web/...`, `/wado`) refuse any request a
  browser marks as coming from another site (`Sec-Fetch-Site`), even a GET: another page cannot make a guest
  use up a download or load images with someone's session. They also carry
  `Cross-Origin-Resource-Policy: same-origin`. Weasis and scripts send no such header and are unaffected.
* Strict `Content-Security-Policy` (no inline scripts, no external resources) except on the OHIF pages,
  `X-Frame-Options: DENY`. The custom CSS (Settings > Appearance) cannot load anything either: `@import`,
  `url(...)`, `image-set(...)` and backslashes (CSS escapes that could spell them) are refused.
* DICOM text is only ever inserted into the page as text, never as HTML.
* Orthanc ids, DICOM UIDs, modality codes, DICOM destinations and proxy paths are validated; a destination
  is only ever *picked* from Orthanc's own list, never built from user text.
* Viewer proxy is GET-only; neither staff nor guest credentials ever reach Orthanc.
* **Configuration is admin-only and intranet-only**: the settings and DICOM-node routes require the `admin`
  permission and are not registered on the internet-facing port (nor reachable with Cloudflare headers).
  Creating and revoking links needs the `share` permission (revoking someone else's needs `admin`).
* Uploaded logo/icon files are identified by content, size-limited, and SVGs must be free of scripts; they are
  served sandboxed. Only administrators on the intranet can change them.
* Settings are validated before they are saved; the Orthanc password is write-only and masked in logs; a new
  listener address is opened before the old one is released, so a typo cannot take the portal down.
* A saved password or client secret (Orthanc, mail server, Microsoft 365) stays with the server it was entered
  for: when that address changes to another server, it must be typed again (or removed), so nobody at an
  administrator's browser can redirect it to a server of their own.
* Audit log (logins with IP, uploads, downloads, sends, Weasis launches, user changes, **settings and
  DICOM-node changes**, **links created, opened, failed, downloaded and revoked**).

Operational advice:

* Change every default password; use long passwords for `admin`.
* **Back up** the `portal-data` volume (users, audit, transfers) and the Orthanc volume (images).
* Do not publish Orthanc's port 8042; keep the DICOM port 4242 on the intranet.
* Let only cloudflared reach the internet port (8081): the Docker setup does not publish it; without Docker,
  listen on `127.0.0.1:8081` when cloudflared runs on the same machine. On that port the visitor's address
  comes from Cloudflare's `CF-Connecting-IP` header, which someone connecting directly could make up (the
  per-link lock still holds, but the per-address lock and the addresses in the audit log would not).
* `portal.db` holds the Orthanc password: restrict access to it and to its backups.
* Sessions and tokens live in memory: restarting the portal signs everybody out.
* The audit log and the finished transfers are kept **15 days** by default, then deleted automatically. If your
  policy asks for a longer record, raise *Keep the audit log for (days)* in Settings (0 = keep everything).
* There is no per-study access control for staff: every user with `read` sees every study **of the Orthanc
  servers their account may use** (section 5). The server check is made on every request: a study of another
  server answers 404, its searches skip it, and the viewers never read it. Guests see only the study they were
  invited to, on its server.
* Saved passwords (Orthanc servers, mail server) never travel to an address typed in a form: a save that moves
  an address needs the password typed again, and *Test connection* tries a saved password only on its saved
  address.
* The update check reads GitHub's public release list over HTTPS and sends nothing about the installation;
  release links are only shown when they are web addresses, and the answer's size is limited. Switch it off
  where the portal must not reach the internet.
* OHIF is third-party code served from the portal's origin; keep Orthanc and its plugins up to date.
* Medical data is regulated (GDPR/HIPAA...). This tool gives you the controls; policies and risk assessment
  remain your responsibility.

---

## 12. API reference

All JSON. State-changing calls need the header `X-Requested-With: portal`.
"intranet" = only registered on the staff listener (default `:8080`); "internet" = only on the invitation listener
(default `:8081`).

**Adding another Orthanc server.** *Settings > Orthanc > Other Orthanc servers*: **Add a server**, then its
name, key (fixed once saved: it is in the IDs and links), address, account (the password is write-only, as
for the default server), log folder, badge colour, *Included in searches when no server is chosen* and *On*;
**Test connection** tries it (a saved password only with its saved address); ↑ / ↓ set the order; **Remove**
is refused while links, rules or roles use it. Everything is saved with the form, and new names apply at once.
The list starts with the **default server**: the one of *Orthanc connection* above, where its address, account
and name (*Name of this server*) are set. Plain study IDs and older links are its own, so it is always on,
always first and cannot be removed. *Included in searches...* is not "default server": several servers can
have it. The same is possible through the API
(`"orthanc_servers"`, below). With two or more servers the pages show their server controls; *Settings >
Users* and *Security & roles* choose who may use which server. `POST /api/admin/orthanc/test` takes
`"server": "<key>"` to test another server.

**IDs and several Orthanc servers.** `{id}` is Orthanc's own ID of a study, series, image or job. Besides the
default Orthanc (the *Orthanc connection* settings, key `main`), the portal can reach other Orthanc servers, set
in the `orthanc_servers` setting. Everything works with every server: searching, viewing, downloads,
labels, edits, links, sending, copies, uploads, auto-forward, and the pages that show one server at a time:

```json
"orthanc_servers": [
  { "key": "archive", "label": "Archive 2015-2020", "url": "http://archive:8042",
    "username": "portal", "password": "...", "enabled": true, "searched_by_default": true }
]
```

Orthanc makes its IDs from the DICOM UIDs, so the same study has the **same ID on every server** that holds
it. The IDs of another server are therefore written **`key:id`** (`archive:8a5f3e0b-...`) in every answer,
link and stored record, and accepted that way in every `{id}` below; a plain ID is the default server's, as
before. An unknown or switched-off server answers 404. Studies that one Orthanc must handle together (one ZIP,
one patient CD, one share link) must all be on the same server. A server's password is write-only, like the
others (`password_set` in the answers; an empty password keeps the saved one, `"clear_password": true`
removes it), and must be typed again when its address moves to another server.

* **Searching.** `GET /api/studies` and `GET /api/series` take `servers=main,archive` (keys); without it they
  search the servers marked `searched_by_default`. Only servers the account may use (section 5) count:
  any other key is "unknown" (400). The servers are asked at the same time (10 s each at most) and their
  answers merged in the chosen order. The same study (or series) on several servers is **one row**, with
  `server` (the copy its `id` names: the first server in the configured order) and `servers` (every server
  searched that holds it), and a study also `copies: [{ "server", "id" }]` (each copy's own ID). Its
  menu **Open the copy on...** switches the row (or the study window) to another copy, so every button then
  uses that server. The page adds `servers` (those searched) and, when some did not answer,
  `unavailable: [{ "server", "label", "error" }]`: the results then come from the others. A search over
  several servers cannot page beyond the first 5,000 results (400: narrow it).
* **`GET /api/stats`** gives the total and `servers: [{ "key", "label", "studies" }]`. In the total, a study on
  several servers counts **once** (the distinct study IDs of their lists, recounted at most every 5 minutes;
  the plain sum when a server does not answer). The header shows the total, then each server's count.
* **The Server column** of the studies lists is one of the columns of *Settings > Search & labels* (moved or
  hidden like the others; installations upgraded from before it get it at the end). It is shown only to
  people who use several servers.
* **Sending.** Each server sends its own studies, to its own destinations (DICOM nodes, peers and DICOMweb
  servers are set in each Orthanc's configuration): `GET /api/modalities?server=key`. Studies sent together
  (`POST /api/send`) must be on one server. The Transfers list follows each job on its server.
* **Copy to another server.** `POST /api/studies/{id}/copy` `{ "server": "archive", "delete_original": false }`
  (permission `send`, both servers among the account's). The portal copies the study image by image, from
  one Orthanc to the other, so the servers need no peer configuration. The copy is a transfer (direction
  `copy`) with its progress. *Delete the original* needs the `delete` permission and deleting switched on,
  and happens only when every image was copied. The study's menu offers it as **Copy to server...**.
* **Uploads.** `POST /api/upload?server=key` (the default server without it); the Uploads page offers
  *Upload to* (remembered by the browser). An upload link stores into the server chosen when it is made
  (`"server"` in `POST /api/upload-links`; links made before several servers: the default one), and lists
  its studies with that server's IDs.
* **Auto-forward.** Each server's list of changes is read, with its own position. A rule watches the servers
  in its `servers` (empty = all). A study is sent by the server it arrived on, to one of that server's
  destinations (they need the same name in each Orthanc's configuration); the target `server:<key>` copies it
  to that other Orthanc server instead. The email names the server ("Stored on"), and a study is announced
  once per server. A server a rule uses cannot be removed.
* **Pages that show one server at a time** (Jobs, System and the Orthanc log, DICOM nodes, worklists, query /
  retrieve, Statistics) have a server choice at the top (remembered per page by the browser). Their API takes
  `?server=key` (the default server without it); query / retrieve searches the systems of that server's
  Orthanc and retrieves into it, and each server's log folder is its own. The "Orthanc is not reachable"
  notice of administrators names the server that does not answer.
* **`GET /api/me`** lists the servers the account may use (`orthanc_servers`: key, label, colour); the page
  shows its server controls only with two or more. Users (`/api/admin/users`) and roles have `servers`:
  `null` = every server, or a list of keys (at least one).
* **Viewers.** OHIF and Weasis keep using `/dicom-web`, `/wado` and `/ohif`. Each request names a study UID,
  and goes to the server it was opened from (`server=` on the OHIF page and on `/api/weasis/link`, among the
  account's servers), otherwise to the first of the account's servers that holds that study. A study search
  that names no study (OHIF's list of the patient's other studies) asks every server of the account and merges
  the answers. Prefixed paths per server cannot work: the DICOMweb plugin writes absolute links to
  `/dicom-web/` into its answers.

**Staff (intranet)**

| Method & path | Permission | Purpose |
|---|---|---|
| `POST /api/login`, `POST /api/logout`, `GET /api/me` | none / session | Session (`/me` returns the permissions, the `role` and `features`: `ohif`, `thumbnails`, `share`, `simplified` (home page and icon options)) |
| `GET /api/studies?patient_name=&patient_id=&accession_number=&description=&modality=&date_from=&date_to=&order=&limit=&offset=` | read | Search studies (`modality=ct,rx`; `order=received` = last received first, otherwise newest study date) |
| `GET /api/stats` | read | `{ "studies": N, "servers": [...] }`: number of studies in Orthanc (in all, and per server) |
| `GET /api/studies?...&birth_from=&birth_to=&patient_sex=&referring_physician=&requesting_physician=&institution=&other_patient_ids=&study_uid=&labels=a,b&labels_mode=any\|all&no_labels=true&sort=&dir=asc\|desc` | read | The other filters and the sort of the Studies search (`sort`: patient, patient_id, birth_date, sex, other_ids, study_date, description, accession, referring, requesting, institution, received) |
| `GET /api/labels` | read | Every label with its number of studies, the allowed ones, and whether the caller may change them |
| `PUT/DELETE /api/studies/{id}/labels/{label}` | labels or admin | Put a label on a study / take it off; answers the study's labels |
| `GET /api/studies/{id}/series` | read | Series of a study |
| `GET /api/series?...&body_part=` | read | Search series |
| `GET /api/studies/{id}/thumbnail`, `GET /api/series/{id}/thumbnail` (`?size=64\|128\|256`) | visualize | Preview JPEG (404 = nothing to show) |
| `GET /api/weasis/link?study_uid=` | visualize | Build the `weasis://` link |
| `GET /dicom-web/*`, `GET /wado`, `GET /ohif/*` | visualize (session cookie or Weasis bearer token) | Read-only viewer proxy |
| `POST /api/upload` (raw body) | upload | Upload one file |
| `GET /api/studies/{id}/download[?dicomdir=true]` | download | ZIP of a study |
| `GET /api/series/{id}/download[?dicomdir=true]` | download | ZIP of a series |
| `GET /api/modalities` | send | DICOM destinations |
| `POST /api/studies/{id}/send` `{ "target": "alias" }` | send | Start sending a study |
| `POST /api/series/{id}/send` `{ "target": "alias" }` | send | Start sending one series only (same destinations; `{ transfer_id, job_id }`) |
| `GET /api/transfers` | send | Recent transfers + live job state |
| `POST /api/studies/{id}/share` `{ "minutes": 2880, "downloads": 1, "note": "", "email"?: { "to", "message"?, "include_password"? } }` | share | Create an invitation (`hours` is still accepted instead of `minutes`): answers `{ id, url, password, password_kept, expires_at, minutes, max_downloads, label, email: { sent, to, error?, password_email?: { sent, error? } } }` (`password_email` when the password went in a separate email) |
| `PUT /api/shares/{id}` `{ "minutes"?, "downloads_left"?, "note"?, "new_password"?, "email"? }` | share (creator) or admin | Change a link that was not revoked (`minutes` from now, also for an expired link) and optionally email the update; answers the new `password` when one was asked, and `email` |
| `POST /api/shares/{id}/password` | share (creator) or admin | `{ password }` of an active invitation, if passwords are kept (409 otherwise); recorded in the audit log |
| `GET /api/shares` | share | The caller's invitations (admins: everyone's) with status, downloads used, openings |
| `POST /api/shares/{id}/revoke` | share (creator) or admin | Revoke an invitation at once |
| `GET/POST /api/admin/users`, `PUT/DELETE /api/admin/users/{id}` | admin | Users (with `role`, `servers` and `labels`: `null` = every study; the list adds `effective_role` and `interface`) |
| `GET /api/admin/audit?user=&action=&patient=&study=&q=&from=YYYY-MM-DD&to=YYYY-MM-DD&limit=&before=` | admin | Audit log, newest first: `{ entries: [{ id, ts, username, action, detail, patient, study }], next_before, actions }` (`before` = `next_before` for the next page) |
| `GET /api/admin/audit/export?<the same filters>` | admin | The same entries as CSV (recorded as `audit_exported`) |
| `GET /api/admin/recycle`, `POST /api/admin/recycle/{id}/restore`, `DELETE /api/admin/recycle/{id}` | admin | The recycle bin `{ entries, total_size, days }`; restore one (`{ restored: "<study id>" }`), delete one for good |
| `GET /api/admin/retention`, `POST /api/admin/retention/run` | admin | What the retention rule deletes (`{ enabled, years, before, keep_label, servers: [{ key, count, examples }] }`); apply it now (`{ deleted }`) |
| `GET/POST /api/studies/{id}/notes` `{ "text", "replaces"? }`, `DELETE /api/studies/{id}/notes/{note}` | read | Notes on a study: `{ notes: [{ id, author, text, ts, replaces, replaced, deleted_by, deleted_at }], me, admin }` (every version, oldest first) |
| `GET /api/studies/export.csv?<the parameters of /api/studies>` | download | The studies a search finds, as CSV (`X-Export-Complete: false` when cut at 5000) |
| `PUT/DELETE /api/admin/branding/{logo\|favicon}` (raw file body) | admin | Upload / remove the logo or the website icon |
| `GET/PUT /api/admin/settings` | admin | Read / save the settings (partial update; Orthanc password write-only) |
| `POST /api/admin/orthanc/test` | admin | "Test connection" (saved or typed values) |
| `POST /api/admin/email/test` `{ "to" }` | admin | "Send a test email" with the saved mail server settings: `{ ok, message }` |
| `GET /api/admin/nodes`, `PUT/DELETE /api/admin/nodes/{name}`, `POST /api/admin/nodes/{name}/echo` | admin | Manage DICOM nodes, DICOM ping |
| `POST /api/login/two-factor` `{ ticket, code }` | the ticket of `/api/login` | Second step of a two-step sign-in (`/api/login` then answers `{ two_factor: "code"\|"setup", ticket, qr?, secret? }`); a set-up at sign-in answers the `recovery_codes` too |
| `PUT /api/account/email`, `POST /api/account/password`, `POST /api/account/two-factor/{setup,enable,disable,recovery}` | session | My account |
| `GET /api/shares/{id}/qr` | share (creator) or admin | The link as an SVG QR code (`share` also takes `patient`, `anonymize`, `notify`; `POST /api/shares` takes `label` instead of `studies`) |
| `GET/POST /api/upload-links`, `PUT /api/upload-links/{id}`, `POST .../{id}/revoke`, `POST .../{id}/password`, `GET .../{id}/qr`, `GET .../{id}/studies` | share + upload (+ feature) | Upload links |
| `GET /api/export/cd?studies=a,b` | download (+ feature) | Patient CD / USB ZIP |
| `GET/DELETE /api/recent`, `POST /api/recent/{id}` `{ uid }` | read | My recently viewed studies |
| `GET /api/admin/stats[?refresh=true]` | admin | Statistics |
| `GET/POST /api/admin/backups`, `GET /api/admin/backup/download` | admin | List / make backups, download a fresh copy |

**Guest (internet)**: no session login; the password of the link gives the `share_session` cookie.

| Method & path | Needs | Purpose |
|---|---|---|
| `GET /s/{token}` (also `/`) | none | The invitation page (`static/share.html` + `share.js`) |
| `GET /api/share/{token}/status` | none | `unavailable`, `expired`, `locked` or `open` |
| `POST /api/share/{token}/unlock` `{ "password": "..." }` | none (throttled) | Check the password, set the guest cookie. 400 wrong, 410 expired/revoked, 429 throttled |
| `GET /api/share/{token}/study` | guest cookie | Patient, study, series, server time, expiry, downloads `{max, used, left}`, viewer address |
| `GET /api/share/{token}/download` | guest cookie | ZIP of the shared study; uses one download (403 when none are left, 410 when over) |
| `POST /api/share/{token}/lock` | guest cookie | End this guest session |
| `GET /u/{token}`; `GET /api/upload/{token}/status`, `POST .../unlock`, `POST .../file` (raw body, Content-Length), `GET .../summary`, `POST .../lock` | none / `upload_session` cookie | Upload links: the page, the password, one file (`{ accepted, reason? }`), what was sent |
| `GET /dicom-web/*`, `GET /wado`, `GET /ohif/*` | guest cookie | The viewer, confined to the shared study (no whole DICOM files) |

**Both listeners**

| Method & path | Permission | Purpose |
|---|---|---|
| `GET /api/series/{id}/instances` | read (+ feature) | The images of a series |
| `GET /api/instances/{id}/tags` | tags (+ feature) | Every DICOM tag of one image |
| `GET /api/studies/{id}/tags`, `GET /api/series/{id}/tags` | tags | The DICOM tags every image of the study (series) shares: Orthanc's `shared-tags` |
| `GET /api/instances/{id}/preview`, `/pdf` | visualize (+ feature) | A picture of one image; its encapsulated PDF |
| `GET /api/instances/{id}/download`, `GET /api/series/{id}/nifti` | download (+ feature) | One DICOM file; a series as NIfTI |
| `GET /api/download?studies=a,b&dicomdir=` | download (+ bulk) | Several studies in one ZIP |
| `POST /api/send` `{target, studies}` | send (+ bulk) | Send several studies (one transfer each); targets `alias`, `peer:<name>`, `dicomweb:<name>` |
| `POST /api/shares` `{studies, minutes, downloads, ...}` | share | One link for several studies |
| `DELETE /api/studies\|series\|instances/{id}` | delete (+ feature) | Delete |
| `POST /api/studies\|series/{id}/modify` `{replace, keep_uids}`, `.../move`, `.../anonymize` | edit (+ feature) | Modify, move, anonymize: answers an Orthanc job id |
| `POST /api/studies/{id}/add-series` `{description, files: [data URLs]}` | edit (+ feature) | Add a series of PDF files or pictures |
| `GET /api/jobs/{id}` | edit, delete, send or retrieve | Follow a job started from the portal |
| `GET /api/retrieve/sources`, `POST /api/retrieve/query`, `POST /api/retrieve/retrieve` | retrieve (+ feature) | Query / retrieve |
| `GET/POST /api/worklists`, `PUT/DELETE /api/worklists/{id}` | worklists (+ feature) | Modality worklists |
| `GET /api/admin/system`, `PUT /api/admin/system/log-level`, `GET /api/admin/system/metrics`, `GET /api/admin/orthanc?path=` | admin (+ feature) | The System page |
| `GET /api/admin/system/log?file=&lines=`, `GET /api/admin/system/log/download?file=` | admin (+ feature) | The end of one of Orthanc's log files (from the folder of Settings > Orthanc); one whole file |
| `GET /api/admin/jobs`, `POST /api/admin/jobs/{id}/cancel\|pause\|resume\|resubmit` | admin (+ feature) | The Jobs page |
| `GET /stone-webviewer/*`, `/volview/*`, `/wsi/*` | visualize | The other viewers of Orthanc's plugins (staff only) |
| `GET /api/public` | none | Branding: name, window title, logo, icon, login notice, `theme` (colours), `format` (dates and names) |
| `GET /branding/custom.css` | none | The custom CSS of Settings > Appearance |
| `GET /branding/logo`, `GET /branding/favicon` | none | The uploaded logo / website icon (or the built-in mark) |
| `GET /healthz` | none | Liveness probe |

---

## Licence

Orthanc Portal is under the **BSD 3-Clause License** (see `LICENSE`), copyright Huma2000. The program includes
Rust crates under permissive licences (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode...): their notices are in
`THIRD-PARTY-LICENSES.txt`, written by `python tools/third_party_licenses.py` (run it before a release; the
release zip and the Docker image include it). Weasis, put on patient CDs, keeps its own licence and notice in
`viewer/LICENSES/` on each CD.

---

## 13. Project layout

```
Cargo.toml            dependencies
.env.example          every setting, documented
Dockerfile            container image
deploy/               option B: docker-compose.yml (preconfigured Orthanc + portal + tunnel), .env.example, orthanc.json; cloudflared-config.yml (tunnel run on the host, option C)
deploy/existing-orthanc/  option A: docker-compose.yml + .env.example (portal + tunnel, for an Orthanc you already have)
static/               staff UI: index.html + app.js; guest page: share.html + share.js; app.css (both), favicon.svg (the default mark); i18n/es.json (the Spanish translation); all embedded in the binary and sent gzip-compressed to browsers that accept it (app.js: 280 KB -> 80 KB), with an ETag so an unchanged file costs a 304. The two HTML files are templates: title, icon and language are filled in per request
src/main.rs           start-up, background cleanup, graceful shutdown
src/config.rs         the few bootstrap values from the environment
src/settings.rs       every web-editable setting: defaults, validation, saved copy, roles
src/server.rs         runs / re-opens the two listeners while the program runs
src/error.rs          AppError -> HTTP status + JSON
src/permissions.rs    the twelve permissions and the rules between them
src/db.rs             SQLite: users, audit log, transfers, share links, saved settings
src/auth.rs           passwords, sessions, tokens, Cloudflare detection, request guards (staff and guest)
src/sharing.rs        invitation rules: password and link generation, what a guest may read (with unit tests)
src/branding.rs       uploaded logo / website icon: content checks, SVG safety, memory copy
src/thumbnails.rs     chooses the preview image of a study/series, memory cache
src/orthanc.rs        Orthanc REST client (find, upload, archive, nodes/jobs, viewer proxy), reconfigurable live
src/models.rs         study / series / DICOM-node JSON shapes sent to the browser
src/util.rs           validation and helpers
src/state.rs          shared application state
src/routes/           session, studies, thumbnails, upload, download, send (DICOM nodes, peers, DICOMweb), viewer (Weasis + proxy), shares (staff: create/list/revoke), guest (invitation page and API), admin, settings, branding, labels, router;
                      files (images, tags, PDF, single files, NIfTI, ZIP of several), manage (delete, modify, move, anonymize, add a series),
                      retrieve (query / retrieve), worklists, system (Configuration > System and Jobs)
```

---

## 14. Testing status, first-run checklist, troubleshooting

The code compiles without warnings on current stable Rust (1.99), passes `cargo clippy --all-targets` with no warnings, is
formatted with `rustfmt` (see `rustfmt.toml`), and its dependencies were checked against the RustSec advisory
database (no known vulnerable version in `Cargo.lock`). The automated tests live in the **`tests/`** folder:

* `tests/feature_tests.sh`: **297 checks** of the features of section 9c on a fresh portal: two-step sign-in
  (set-up, codes used once, recovery codes, required mode, reset), My account, link notifications (and that they
  never name the patient), anonymized copies (made, shown, deleted on revocation), whole-patient links, QR codes,
  upload links (password, nothing leaked, size limit, non-DICOM files, revocation), the patient CD export (with
  and without a viewer folder), backups, statistics, recently viewed and an auto-forward rule fired by Orthanc's
  change list, and that every feature can be switched off (also for what is already under way). **Several
  Orthanc servers**: a second fake Orthanc (port 18043) holding the same studies under the same IDs, and checks
  for every part: `key:id` IDs, searches merged with one row per study, the distinct study count, a server
  that does not answer, viewers routed by study UID, downloads, labels, edits and their jobs, links and their
  guests, sending from each server, copying between servers (and from an auto-forward rule), uploads and
  upload links into a chosen server, auto-forward per server, the audit log naming the server, the thumbnail
  cache kept apart, and **accounts limited to some servers** (searches, IDs, viewers, bulk send, uploads and
  the pages that only work with the default server).
* `tests/server_tests.sh`: **662 checks** of the server against a fake Orthanc (`tests/mock_orthanc.py`) and a
  fake mail server (`tests/mock_smtp.py`):
  the two doors (staff portal vs invitation links only, Cloudflare headers refused on the intranet port), creating
  links with the default and the limited validity/downloads, the password gate and its throttling, what a guest
  sees, **the confinement to the shared study** (other studies, unfiltered searches, whole DICOM files, WADO
  without a picture type, series and images of other studies written under the shared one, disguised
  parameter names, requests from other sites), the **counted downloads** (including 8 simultaneous clicks on a 3-download link),
  running out of downloads while viewing continues, expiry, revocation, search and modality filters,
  thumbnails, sending and job tracking, upload/download, branding including malicious files, live settings,
  login hardening, caps, ETag/headers, compression of the built-in files, concurrent administrators, and **talking to Orthanc with an account, without
  one, and when it refuses the portal** (what is sent, what is not, the message for each case), an
  administrator changing their own password (every other session of that account is signed out), and the
  portal in Spanish (the setting, the dictionary on both listeners, the pages and the invitation emails);
* `tests/ui_tests.js`: **246 checks** of both web pages in a simulated browser (jsdom): the Share dialog and the
  Shares tab, the guest page (password, study, series, countdown, downloads left, expiry, revoked, 0-download
  links, no OHIF), what each kind of staff account sees, search, the with/without-account choice in Settings,
  and the translations (every `t()` text translated, the language menu, the portal's language, the server's
  messages and the invitation page in Spanish), and with two Orthanc servers: the server buttons of the
  searches, the Server column and its badges, "Open the copy on...", "Copy to server...", "Upload to", the
  study count per server, and the server choice of users and roles;
* `cargo test`: **92 unit tests** (image validation; password and link generation; the rules that confine a guest
  to one study; account / no account and the wording of Orthanc refusals; the thumbnail cache; tokens and sessions;
  the role of a user, settings saved by earlier versions, the appearance settings; email addresses, invitation texts (English and Spanish), the hourly email limit and
  the rule that the mail server password never travels unencrypted).

**Against real Orthanc servers: `tests/real_orthanc/`.** How the portal was checked against two real Orthanc
servers with the real DICOMweb and OHIF plugins, in a real browser (OHIF drawing each server's copy of a
study, accounts limited to one server, a study copied between servers): what was downloaded, the set-up, the
scripts and the results.

**Trying it by hand: `tests/dev_env.sh`.** It builds the portal and starts it with the fake Orthanc in a demo
mode (14 studies with preview images; every uploaded file becomes a new study), on its own ports and in its own
folder (`tests/.dev-env`, not committed), so it never collides with the tests or a real installation:

| Command | What it does |
|---|---|
| `tests/dev_env.sh start` | Builds and starts everything; the first time, creates demo accounts (one per kind of user) and invitation links in every state. Prints the addresses and passwords |
| `tests/dev_env.sh guest [N]` | **See what a person outside sees**: makes a new invitation link for demo study N (1-14), prints the link and its password, and opens it in your browser. `NO_BROWSER=1` only prints them |
| `tests/dev_env.sh mail [N]` | The last email the portal sent (share invitations, test emails), as the recipient reads it; `mail 10` lists the last 10. The environment's fake mail server sends nothing anywhere: it keeps every email in `tests/.dev-env/mail/` as an `.eml` file any mail program opens |
| `tests/dev_env.sh shares` | Adds another set of demo invitation links (active, no downloads left, view only, about to expire, expired, revoked, made by another user) |
| `tests/dev_env.sh restart` / `stop` / `status` | Rebuild after a code change and start again (users and settings are kept), stop, check |
| `tests/dev_env.sh reset` | Stop and forget everything |

The staff portal is `http://127.0.0.1:19080`; invitation links use `http://localhost:19081`. The different host
name matters: browsers keep cookies per host name, so the invitation page never sees your staff sign-in, exactly
as for a real person outside. Every link the script makes is
written with its password to `tests/.dev-env/guest-links.txt`. Links made in the portal itself (*Share...* on a
study) also open locally, since the environment's public address for share links is its own invitation port.

Run them all with `tests/run_all.sh` (needs Python 3, `curl`, and `npm install` once inside `tests/`; build
first with `cargo build`; set `PORTAL_BIN=target/release/orthanc-portal` to test the release binary). They run
on Linux, macOS and **Windows (Git Bash)**: there `python` is used when `python3` is not available, and the
one check of Unix file permissions (the database is readable by its owner only) is reported as skipped, since
Windows has no such permissions. The scripts stop only the processes they started themselves (by their process
numbers), so they never touch a portal or an Orthanc you are running. The
portal has **not** been run against a real Orthanc, a real OHIF
plugin, a real Weasis or a real DICOM destination here, and the compose files were validated with
`docker compose config` but **never started** (no Docker daemon was available), so on first use please verify:

0. **Settings > Orthanc connection > Test connection** shows your Orthanc version, the DICOMweb and OHIF
   plugins and the number of DICOM nodes.
1. **Modality filter**: select CT and RX; results include only those modalities.
2. **Browser viewer**: *View, Browser viewer (OHIF)* loads images (needs the OHIF plugin with
   `"DataSource": "dicom-web"`).
3. **Weasis**: *View, Weasis* loads the study (Weasis installed, DICOMweb plugin enabled, portal address
   reachable from the workstation).
4. **DICOM nodes**: add your real node, press **Test** (it must answer), then use **Send to...** on a small study
   and watch it reach *Success* in **Transfers**.
5. **Share a study**: in *Settings > Share links* enter the public address, then *Share...* on a study. Open the
   link in a private window (or on a phone using mobile data), type the password: you must see only that
   study, *View online* must load the images and *Download (ZIP)* must give a file and lower the counter.
   Try a second download (refused), then *Revoke* in the *Shares* tab and reload the guest page.
6. **Thumbnails**: the Search page (Studies and Series) and the home page show pictures. Not every image can be rendered (for example some
   JPEG 2000 files depending on how your Orthanc was built); those get the modality placeholder.

| Symptom | Likely cause |
|---|---|
| Red "Orthanc:" strip at the top of the page, or "Orthanc ... is not supported" in the log | Orthanc unreachable, wrong credentials, or older than 1.12.5 / no `HasExtendedFind`. Fix it in **Settings > Orthanc connection**; the portal keeps running meanwhile |
| The portal does not start: "cannot start the intranet listener ... address already in use" (or `docker compose up` says "port is already allocated") | Another program uses that port: pick a free one, see [Changing the ports](#changing-the-ports) |
| I changed the port and lost the page | Settings shows a link to the new address; if the new address is unusable the old one is kept. Last resort: start once with `RESET_SETTINGS=true` |
| A DICOM node I added disappears after restarting Orthanc | Orthanc is not running with `"DicomModalitiesInDatabase": true` |
| Saving settings says "Cannot listen on ..." | That address is already used by another program or is not an address of this machine |
| "The Orthanc server is unreachable" | Wrong `ORTHANC_URL`, Orthanc down, or firewall between them |
| "Orthanc refused the account '...' (wrong user name or password)" | Correct the account in **Settings > Orthanc connection** |
| "Orthanc asks for a user name and password, but the portal is set to connect without an account" | Your Orthanc has users: choose *With an account* and enter it, or let Orthanc accept this computer without one |
| "Orthanc refuses this machine (HTTP 403)" | Orthanc (or the proxy in front of it) only accepts a list of allowed computers and the portal's address is not in it. See the table *Which address does Orthanc see?* in section 3; in Docker it is not `127.0.0.1` |
| "Orthanc does not allow the account '...' to do this (HTTP 403)" | The account exists but lacks permissions in Orthanc, or the portal's address is not accepted |
| Search error mentioning `Limit`/`Since` or a tag | Orthanc refused that filter for your index; the message comes from Orthanc |
| No "OHIF" button | OHIF plugin not loaded (see `GET /plugins` on Orthanc), or switched off in *Settings > General > Viewers and uploads* |
| No "Weasis" button | Switched off in *Settings > General > Viewers and uploads* |
| OHIF or Weasis shows no images; "Orthanc's DICOMweb plugin does not trust the address..." | DICOMweb plugin after 1.24 without `AllowedHosts`: add `"AllowedHosts": ["*"]` to the `"DicomWeb"` section of `orthanc.json` and restart Orthanc |
| OHIF opens but shows no images / 404 on `/studies/...` | The plugin uses its default `dicom-json` data source: set `"OHIF": {"DataSource": "dicom-web"}` |
| OHIF page stays blank | Check the browser console for blocked resources; OHIF pages use the relaxed policy in `security_headers` (`src/routes/mod.rs`) |
| Weasis starts but shows no images | DICOMweb plugin disabled; or the workstation cannot reach the portal address in the link; or the token expired (click View again) |
| "Send to..." says no destination | No DICOM node yet (add one in **Settings > DICOM nodes**), or all have *Send* blocked |
| A transfer ends in Failure | Orthanc's explanation is shown under the state; usually the remote node does not know Orthanc's AET or is unreachable (try a DICOM echo from Orthanc) |
| A visitor from the internet gets "This address is for the intranet only" | The tunnel points to 8080: change it to 8081 |
| *Share...* says "Sharing is not set up yet" | An administrator must enter the public address in *Settings > Share links* |
| The guest opens the link and sees "This link is not available" | The link was revoked, or the address is wrong or incomplete (it must be the whole `/s/<48 characters>`) |
| The guest sees "This link has expired" | The validity ran out; create a new link (the old one cannot be extended) |
| The guest lost the password | **Password** in the Shares list shows it again while the link is active. If showing passwords again is switched off (or the link is older than this feature): revoke the link and create a new one |
| "Too many attempts" on the invitation page | Several wrong passwords: that link (or that address) is locked for a few minutes (*Settings > Sessions and sign-in security*) |
| The guest's *View online* button is grey | The OHIF plugin is not available in Orthanc (see *Requirements*); the ZIP download still works |
| The guest says the viewer opens but some images do not show | Some object types need whole DICOM files, which guests never get through the viewer address; use the ZIP, or Weasis on the intranet |
| A guest started a download and it did not finish | It still used one of the allowed downloads (a started download counts); create a new link with more downloads |
| Every thumbnail is a grey placeholder | Thumbnails switched off in Settings, the user lacks `visualize`, or Orthanc cannot render those images (check `GET /instances/{id}/rendered` on Orthanc) |
| Thumbnails are slow on the first view of a big study | Orthanc is decoding images; they load as you scroll and are then cached in memory (raise *Thumbnail cache* if you browse many studies) |
| The tab still shows the old icon after I changed it | Browsers cache favicons aggressively: reload the page, or close and reopen the tab |
| My logo is refused | Only PNG, JPEG, WebP, GIF or SVG up to 1 MB (icon: up to 256 KB). An SVG with scripts, event handlers or `<foreignObject>` is refused: export a plain SVG |
| My logo looks too small or cut | It is shown about 32 px high (48 px on the login page) and at most 220 px wide: use a wide image with a transparent background |
| "Too many failed attempts" for everybody in one office | The limit per *address* was reached (4 times the per-account limit). It clears after the lockout time; raise the numbers in *Settings > Sessions and sign-in security* if your staff share one address |
| The password page works on the intranet address but the cookie is refused through Cloudflare (or the reverse) | `COOKIE_SECURE=true` over plain HTTP, or `never` over HTTPS; keep `auto` |

---

## 15. Maintenance

Before publishing a change: `cargo fmt`, `cargo clippy --all-targets`, `cargo test`, `cargo build --release`.
Check the dependencies for known vulnerabilities regularly (for example monthly) with
[`cargo audit`](https://crates.io/crates/cargo-audit) and update with `cargo update` (patch-level updates are
compatible). The portal itself needs no maintenance task: sessions, tokens and old audit records are cleaned up
automatically (audit retention is a setting). Set a backup folder in *Settings > Backups* (section 9c): the
database holds the users, settings, audit log and links.

Known limits, by design: Orthanc credentials are stored in `portal.db` in clear (the portal must use them);
there is no per-study access control; sessions live in memory; the portal writes no access log of its own (the
audit log records sensitive actions only). Two dependency upgrades were deliberately left for a later,
separate step because they are major versions with API changes: `reqwest` 0.12 -> 0.13 and `argon2` 0.5 -> 0.6.
