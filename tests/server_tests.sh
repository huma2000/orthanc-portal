#!/bin/bash
# End-to-end tests of the portal's server side, against a fake Orthanc (see mock_orthanc.py).
#   tests/server_tests.sh            (uses target/debug/orthanc-portal; PORTAL_BIN=... to test another binary)
source "$(dirname "$0")/lib.sh"
stack_fresh
cd "$WORK"

# ---- fixtures ---------------------------------------------------------------------------
python3 - <<'PY'
import zlib, struct, os
def png(w, h, rgb):
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
open("logo.png", "wb").write(png(120, 40, (200, 30, 30)))
open("icon.png", "wb").write(png(64, 64, (20, 120, 60)))
open("evil_script.svg", "w").write("<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>")
open("evil_onload.svg", "w").write("<svg xmlns='http://www.w3.org/2000/svg' onload='alert(1)'><circle r='3'/></svg>")
open("notes.txt", "w").write("not an image")
open("big.dcm", "wb").write(os.urandom(2_000_000)); open("small.dcm", "wb").write(os.urandom(5000))
PY

# ---- users ------------------------------------------------------------------------------
A=$(login $F admin SuperSecret123)
mkuser() { body $F $A /api/admin/users -X POST -H "$J" -d "{\"username\":\"$1\",\"password\":\"$2\",\"permissions\":[$3]}" > /dev/null; }
mkuser viewer1 ViewerPass123 '"read","visualize"'
mkuser reader  ReaderPass123 '"read"'
mkuser sender  SenderPass123 '"read","send"'
mkuser capuser CapUserPass123 '"read"'
mkuser sharer  SharerPass123 '"read","visualize","share"'      # may create invitation links
mkuser sharer2 SharerTwoPass123 '"read","share"'                # another person who may share
V=$(login $F viewer1 ViewerPass123); RD=$(login $F reader ReaderPass123); S=$(login $F sender SenderPass123)
SH=$(login $F sharer SharerPass123); SH2=$(login $F sharer2 SharerTwoPass123)
tok() { body $F $1 "/api/weasis/link?study_uid=1.2.3" | python3 -c "import sys,json,urllib.parse,re;print(re.search(r'Bearer (\w+)',urllib.parse.unquote(json.load(sys.stdin)['uri'])).group(1))"; }
# newlink NAME COOKIE JSON: creates an invitation as a staff member and keeps its parts in NAME_JSON,
# NAME_TOKEN, NAME_PW and NAME_ID (the password can only be read in this one answer).
newlink() {
  local out; out=$(mkshare "$2" "$3")
  printf -v "$1_JSON" '%s' "$out"
  printf -v "$1_TOKEN" '%s' "$(echo "$out" | py "d['url'].rsplit('/s/',1)[1]")"
  printf -v "$1_PW" '%s' "$(echo "$out" | py "d['password']")"
  printf -v "$1_ID" '%s' "$(echo "$out" | py "d['id']")"
}

echo "== two doors: the staff portal (intranet) and the internet listener (invitation links only)"
ME=$(body $F $A /api/me)
ok "intranet admin has all thirteen permissions" "$(echo $ME | py "','.join(d['permissions'])")" "read,visualize,upload,download,send,share,admin,labels,delete,edit,retrieve,worklists,tags"
hasnt "accounts no longer have a remote/full 'scope'" "$ME" '"scope"'
ok "share is a permission that needs 'read' (400 without it)" "$(code $F $A POST /api/admin/users -H "$J" -d '{"username":"badshare","password":"BadSharePass123","permissions":["share"]}')" "400"
ok "the Exporter and Clinical roles include share" "$(body $F $A /api/admin/settings | py "[ 'share' in r['permissions'] for r in d['settings']['roles'] if r['key'] in ('exporter','clinical')]")" "[True, True]"
OUT=$(body $F $A /api/me -H 'CF-Connecting-IP: 1.2.3.4' -H 'Cf-Ray: abc' -w ' [%{http_code}]')
has "Cloudflare headers on the intranet port: refused (403)" "$OUT" "\[403\]"
has "...and the message sends the visitor to their invitation link" "$OUT" "invitation link"
ok "Cloudflare headers: the page itself is refused" "$(curl -s -o /dev/null -w '%{http_code}' -H 'Cf-Ray: abc' $F/)" "403"
ok "Cloudflare headers: DICOMweb is refused" "$(curl -s -o /dev/null -w '%{http_code}' -H "Cookie: portal_session=$V" -H 'CF-Connecting-IP: 1.2.3.4' $F/dicom-web/studies)" "403"
ok "Cloudflare headers: login is refused" "$(curl -s -o /dev/null -w '%{http_code}' -H "$H" -H "$J" -H 'Cdn-Loop: cloudflare' -d '{"username":"admin","password":"SuperSecret123"}' $F/api/login)" "403"
ok "the health check still answers with Cloudflare headers" "$(curl -s -o /dev/null -w '%{http_code}' -H 'Cf-Ray: abc' $F/healthz)" "200"
for r in "POST /api/login" "GET /api/me" "GET /api/studies" "GET /api/series" "GET /api/studies/$SID/series" "POST /api/upload" "GET /api/studies/$SID/download" "GET /api/series/$SER/download" "GET /api/modalities" "POST /api/studies/$SID/send" "GET /api/transfers" "POST /api/studies/$SID/share" "GET /api/shares" "POST /api/shares/1/revoke" "GET /api/admin/users" "GET /api/admin/audit" "GET /api/admin/settings" "GET /api/admin/nodes" "PUT /api/admin/branding/logo" "GET /api/weasis/link" "GET /api/studies/$SID/thumbnail" "GET /static/app.js"; do set -- $r
  ok "internet listener: $1 $2 does not exist" "$(code $G $A $1 $2 -H "$J" -d '{}' | sed 's/405/404/')" "404"; done
ok "internet listener: the staff cookie opens nothing there (DICOMweb 401)" "$(code $G $V GET /dicom-web/studies)" "401"
ok "internet listener: not signed in, DICOMweb 401" "$(curl -s -o /dev/null -w '%{http_code}' $G/dicom-web/studies)" "401"
ok "internet listener: not signed in, OHIF 401" "$(curl -s -o /dev/null -w '%{http_code}' $G/ohif/viewer)" "401"
ok "internet listener: not signed in, WADO 401" "$(curl -s -o /dev/null -w '%{http_code}' "$G/wado?requestType=WADO&studyUID=$UID_&contentType=image/jpeg")" "401"
ok "internet listener: the invitation page exists" "$(curl -s -o /dev/null -w '%{http_code}' $G/)" "200"
ok "internet listener: the health check is public" "$(curl -s -o /dev/null -w '%{http_code}' $G/healthz)" "200"
ok "internet listener: the portal name and logo are public" "$(curl -s -o /dev/null -w '%{http_code}' $G/api/public)" "200"

echo "== the intranet keeps Weasis and the unrestricted viewer proxy (staff, with accounts)"
ok "features: the browser viewer is offered" "$(body $F $V /api/me | py "d['features']['ohif']")" "True"
ok "Weasis link works for a user with visualize" "$(code $F $V GET '/api/weasis/link?study_uid=1.2.3')" "200"
ok "Weasis link needs visualize (read-only user: 403)" "$(code $F $RD GET '/api/weasis/link?study_uid=1.2.3')" "403"
ok "Weasis is offered by default (features.weasis)" "$(body $F $V /api/me | py "d['features']['weasis']")" "True"
put $A '{"weasis_enabled":false}' > /dev/null
ok "Weasis switched off: no link is made (403)" "$(code $F $V GET '/api/weasis/link?study_uid=1.2.3')" "403"
ok "...and the UI is told (features.weasis)" "$(body $F $V /api/me | py "d['features']['weasis']")" "False"
put $A '{"weasis_enabled":true}' > /dev/null
ok "every user gets the visible modality buttons, in order" "$(body $F $V /api/me | py "','.join(b['label'] for b in d['features']['modality_buttons'])")" "CT,MR,US,RX,MG,XA,RF,NM,PT"
ok "a modality button with a wildcard code is refused (400)" "$(put $A '{"modality_buttons":[{"label":"CT","codes":["C*"]}]}' | tail -1)" "400"
put $A '{"modality_buttons":[{"label":"US","codes":["us"],"title":"Ultrasound"},{"label":"CT","codes":["CT"],"visible":false}]}' > /dev/null
ok "order and hiding reach every user (codes upper-cased)" "$(body $F $V /api/me | py "','.join(b['label']+':'+'+'.join(b['codes']) for b in d['features']['modality_buttons'])")" "US:US"
put $A "{\"modality_buttons\":$(body $F $A /api/admin/settings | py "json.dumps(d['defaults']['modality_buttons'])")}" > /dev/null
ok "...and the defaults can be restored" "$(body $F $V /api/me | py "len(d['features']['modality_buttons'])")" "9"

echo "== appearance: colours and the home page"
ok "the colours are public (login and invitation pages)" "$(curl -s $G/api/public | py "sorted(d['theme'])")" "['accent', 'background', 'header', 'mode', 'sidebar']"
ok "a colour that is not #rrggbb is refused (400)" "$(put $A '{"color_accent":"red"}' | tail -1)" "400"
ok "the number of recent studies is limited (400)" "$(put $A '{"simplified_recent_count":500}' | tail -1)" "400"
ok "auto-refresh: on, every 30 s, by default" "$(body $F $V /api/me | py "' '.join(str(d['features']['simplified'][k]) for k in ('recent_auto_refresh','transfers_auto_refresh','refresh_seconds'))")" "True True 30"
ok "an auto-refresh interval under 5 s is refused (400)" "$(put $A '{"auto_refresh_seconds":2}' | tail -1)" "400"
put $A '{"auto_refresh_seconds":60,"transfers_auto_refresh":false}' > /dev/null
ok "the auto-refresh settings reach every user" "$(body $F $V /api/me | py "' '.join(str(d['features']['simplified'][k]) for k in ('transfers_auto_refresh','refresh_seconds'))")" "False 60"
put $A '{"auto_refresh_seconds":30,"transfers_auto_refresh":true}' > /dev/null
put $A '{"color_accent":"#AA3311","theme_mode":"dark"}' > /dev/null
ok "saved colours reach the public page (lower-cased)" "$(curl -s $F/api/public | py "d['theme']['accent']+' '+d['theme']['mode']")" "#aa3311 dark"
# Translations: the portal's language (Settings > Appearance), the dictionary on both listeners
ok "languages: English by default, Spanish offered" "$(curl -s $G/api/public | py "d['language']+' '+','.join(c for c,_ in d['languages'])")" "en en,es"
ok "the Spanish dictionary, on both listeners (the invitation page needs it too)" "$(curl -s $F/static/i18n/es.json | py "str(len(d['texts'])>500 and len(d['messages'])>100)")/$(curl -s $G/static/i18n/es.json | py "d['texts']['Password']")" "True/Contraseña"
ok "...a JSON file the browser may keep (ETag)" "$(curl -s -o /dev/null -w '%{content_type}' $F/static/i18n/es.json)/$(curl -s -D - -o /dev/null $F/static/i18n/es.json | grep -ci '^etag:')" "application/json; charset=utf-8/1"
ok "only the languages the portal has (400)" "$(put $A '{"language":"fr"}' | tail -1)" "400"
put $A '{"language":"es"}' > /dev/null
ok "the portal in Spanish: the pages say so (lang, and the text without JavaScript)" "$(curl -s $F/ | grep -c '<html lang="es">')$(curl -s $G/s/0123 | grep -c 'Esta página necesita JavaScript')" "11"
ok "...and /api/public too" "$(curl -s $G/api/public | py "d['language']")" "es"
put $A '{"language":"en"}' > /dev/null
ok "back in English" "$(curl -s $F/ | grep -c '<html lang="en">')" "1"
put $A '{"simplified_recent_count":8,"simplified_upload_text":"Drop here"}' > /dev/null
ok "every user gets the home page options" "$(body $F $V /api/me | py "str(d['features']['simplified']['recent_count'])+' '+d['features']['simplified']['upload_text']")" "8 Drop here"
ok "there is a single view: nothing about choosing one" "$(body $F $V /api/me | py "'interface' in d['features'] or 'interface_switch' in d['features']")" "False"
for key in simplified_enabled default_interface interface_switch; do
  ok "the retired setting $key is refused (400)" "$(put $A "{\"$key\":true}" | tail -1)" "400"
done
ok "the retired switch_view permission is refused (400)" "$(code $F $A POST /api/admin/users -H "$J" -d '{"username":"oldperm","password":"OldPermPass123","permissions":["read","switch_view"]}')" "400"
VID=$(body $F $A /api/admin/users | py "[u['id'] for u in d['users'] if u['username']=='viewer1'][0]")
ok "the users list shows each user's role (found by its permissions)" "$(body $F $A /api/admin/users | py "[u['effective_role'] for u in d['users'] if u['username']=='viewer1'][0]")" "viewer"
ok "an unknown role is refused (400)" "$(code $F $A PUT /api/admin/users/$VID -H "$J" -d '{"role":"nope"}')" "400"
code $F $A PUT /api/admin/users/$VID -H "$J" -d '{"role":"contributor"}' > /dev/null
ok "the role saved with the account wins over the permissions" "$(body $F $A /api/admin/users | py "[u['effective_role'] for u in d['users'] if u['username']=='viewer1'][0]")" "contributor"
code $F $A PUT /api/admin/users/$VID -H "$J" -d '{"role":""}' > /dev/null
echo "== users follow their role (Settings > Roles)"
ROLES=$(body $F $A /api/admin/settings | py "json.dumps(d['settings']['roles'])")
role_patch() { echo "$ROLES" | python3 -c "import sys,json;r=json.load(sys.stdin);[x.update(permissions=$2) for x in r if x['key']=='$1'];print(json.dumps({'roles':r}))"; }
perms_of() { body $F $A /api/admin/users | py "','.join(sorted([u['permissions'] for u in d['users'] if u['username']=='$1'][0]))"; }
OUT=$(put $A "$(role_patch viewer "['read','visualize','download']")")
ok "a role's permissions are changed" "$(echo "$OUT" | tail -1)" "200"
has "...and the answer names the users that follow it" "$OUT" "viewer1"
ok "a user of that role (found by its permissions) gets the new permissions" "$(perms_of viewer1)" "download,read,visualize"
ok "...and is now linked to the role" "$(body $F $A /api/admin/users | py "[u['role'] for u in d['users'] if u['username']=='viewer1'][0]")" "viewer"
ok "...at once, in the session that was already open" "$(body $F $V /api/me | py "'download' in d['permissions']")" "True"
ok "a user with custom permissions is not changed" "$(perms_of reader)" "read"
has "the audit log says so" "$(body $F $A '/api/admin/audit?limit=20')" "role_applied_to_users"
put $A "{\"roles\":$ROLES}" > /dev/null
ok "the role back as it was: the user follows again" "$(perms_of viewer1)" "read,visualize"
ok "taking the admin right away from your own role is refused (409)" "$(put $A "$(role_patch administrator "['read','visualize']")" | tail -1)" "409"
ok "...and nothing changed" "$(perms_of admin | tr ',' '\n' | grep -c '^admin$')" "1"
code $F $A PUT /api/admin/users/$VID -H "$J" -d '{"role":""}' > /dev/null
mkuser uponly UploadOnlyPass123 '"upload"'
UP=$(login $F uponly UploadOnlyPass123)
ok "total number of studies (from Orthanc's statistics)" "$(body $F $V /api/stats | py "d['studies']")" "1"
ok "...needs the read permission (403)" "$(code $F $UP GET /api/stats)" "403"
body $F $V "/api/studies?limit=8&order=received" > /dev/null
has "recent studies: the last ones received first (Orthanc's LastUpdate)" "$(tail -1 $WORK/find.log)" '"Key": "LastUpdate"'
body $F $V "/api/studies?limit=8" > /dev/null
has "...the search keeps the newest study dates first" "$(tail -1 $WORK/find.log)" '"Key": "StudyDate"'
put $A '{"color_accent":"","theme_mode":"auto"}' > /dev/null
echo "== labels, more search fields and sorting"
ok "an administrator puts a label on a study" "$(body $F $A /api/studies/$SID/labels/urgent -X PUT | py "d['labels']")" "['urgent']"
ok "...the study list shows it" "$(body $F $V /api/studies | py "d['items'][0]['labels']")" "['urgent']"
ok "staff without the labels permission cannot (403)" "$(code $F $V PUT /api/studies/$SID/labels/other)" "403"
ok "a label with a space is refused (400)" "$(code $F $A PUT "/api/studies/$SID/labels/with%20space")" "400"
put $A '{"available_labels":["urgent","teaching"]}' > /dev/null
ok "with a list of allowed labels, another one is refused (400)" "$(code $F $A PUT /api/studies/$SID/labels/insurance)" "400"
ok "every label with its number of studies (allowed ones too)" "$(body $F $V /api/labels | py "[(l['name'], l['count']) for l in d['labels']]")" "[('teaching', 0), ('urgent', 1)]"
body $F $V "/api/studies?labels=urgent,teaching" > /dev/null
ok "search by labels: any of them" "$(tail -1 $WORK/find.log | py "(d['Labels'], d['LabelsConstraint'])")" "(['urgent', 'teaching'], 'Any')"
body $F $V "/api/studies?labels=urgent,teaching&labels_mode=all" > /dev/null
ok "...all of them" "$(tail -1 $WORK/find.log | py "d['LabelsConstraint']")" "All"
body $F $V "/api/studies?no_labels=true" > /dev/null
ok "...without labels (none of the existing ones)" "$(tail -1 $WORK/find.log | py "(d['Labels'], d['LabelsConstraint'])")" "(['urgent'], 'None')"
ok "...not both at once (400)" "$(code $F $V GET '/api/studies?no_labels=true&labels=urgent')" "400"
ok "the label is taken off" "$(body $F $A /api/studies/$SID/labels/urgent -X DELETE | py "d['labels']")" "[]"
put $A '{"available_labels":[]}' > /dev/null
has "labels put on and taken off are in the audit log" "$(body $F $A '/api/admin/audit?limit=10')" "label_removed"
body $F $V "/api/studies?birth_from=1980-01-01&birth_to=1980-12-31&patient_sex=m&referring_physician=house&institution=river&other_patient_ids=OLD" > /dev/null
ok "more search fields: birth date, sex, physician, institution, other IDs" "$(tail -1 $WORK/find.log | py "[d['Query'][k] for k in ('PatientBirthDate','PatientSex','ReferringPhysicianName','InstitutionName','OtherPatientIDs')]")" "['19800101-19801231', 'M', '*house*', '*river*', '*OLD*']"
ok "an unknown sex is refused (400)" "$(code $F $V GET '/api/studies?patient_sex=x')" "400"
body $F $V '/api/studies?patient_id=%22P-001%22' > /dev/null
ok "a value between double quotes is matched exactly" "$(tail -1 $WORK/find.log | py "d['Query']['PatientID']")" "P-001"
body $F $V "/api/studies?study_uid=$UID_" > /dev/null
ok "a study by its StudyInstanceUID (links from other programs)" "$(tail -1 $WORK/find.log | py "d['Query']['StudyInstanceUID']")" "$UID_"
ok "...a malformed one is refused (400)" "$(code $F $V GET '/api/studies?study_uid=1.2.x')" "400"
ok "the study list gives the physician, institution and other IDs" "$(body $F $V /api/studies | py "(d['items'][0]['referring_physician'], d['items'][0]['institution'], d['items'][0]['other_patient_ids'])")" "('HOUSE^GREGORY', 'Riverside Vets', 'OLD-77')"
body $F $V "/api/studies?sort=patient&dir=desc" > /dev/null
ok "sorting by a column (the study date breaks ties)" "$(tail -1 $WORK/find.log | py "[(o['Key'], o['Direction']) for o in d['OrderBy']]")" "[('PatientName', 'DESC'), ('StudyDate', 'DESC'), ('StudyTime', 'DESC')]"
ok "...an unknown column is refused (400)" "$(code $F $V GET '/api/studies?sort=shoe_size')" "400"
ok "...and so is an unknown direction (400)" "$(code $F $V GET '/api/studies?sort=patient&dir=up')" "400"
body $F $V "/api/series?sort=modality" > /dev/null
ok "series can be sorted too" "$(tail -2 $WORK/find.log | head -1 | py "[(o['Key'], o['Direction']) for o in d['OrderBy']]")" "[('Modality', 'ASC')]"
ok "...their parent studies are read in ONE search, by the UIDs the series search returned" "$(tail -1 $WORK/find.log | py "(d['Level'], d['Query']['StudyInstanceUID'])")" "('Study', '$UID_')"
ok "...with the study's modalities too" "$(body $F $V /api/series | py "','.join(d['items'][0]['study']['modalities'])")" "CT,SR"
# Orthanc counts the images (no list of every image's ID), and the series keep their study.
ok "...each series with its image count and study, from a search without image lists" "$(body $F $V /api/series | py "(d['items'][0]['instances_count'], bool(d['items'][0]['study_id']))")/$(grep '"Level": "Series"' $WORK/find.log | tail -1 | py "sorted(d['ResponseContent'])")" "(3, True)/['MainDicomTags', 'Parent']"
ok "an unknown column in the settings is refused (400)" "$(put $A '{"study_columns":["patient","shoe_size"]}' | tail -1)" "400"
put $A '{"study_columns":["patient","accession"],"search_as_you_type":true,"infinite_scroll":true}' > /dev/null
ok "every user gets the columns and the search options" "$(body $F $V /api/me | py "(d['features']['search']['columns'], d['features']['search']['live'], d['features']['search']['infinite'], d['features']['search']['can_edit_labels'])")" "(['patient', 'accession'], True, True, False)"
put $A "{\"study_columns\":$(body $F $A /api/admin/settings | py "json.dumps(d['defaults']['study_columns'])"),\"search_as_you_type\":false,\"infinite_scroll\":false}" > /dev/null

echo "== DICOM node descriptions and transfer progress"
ok "an administrator describes a DICOM node" "$(code $F $A PUT /api/admin/nodes/ris -H "$J" -d '{"aet":"RIS","host":"10.0.0.20","port":104,"description":"Radiology information system"}')" "200"
ok "...too long a description is refused (400)" "$(code $F $A PUT /api/admin/nodes/ris -H "$J" -d "{\"aet\":\"RIS\",\"host\":\"10.0.0.20\",\"port\":104,\"description\":\"$(printf 'x%.0s' $(seq 1 81))\"}")" "400"
ok "staff who can send see the description" "$(body $F $S /api/modalities | py "[n['description'] for n in d if n['id']=='ris'][0]")" "Radiology information system"
T=$(tok $V)
ok "a Weasis token works on the intranet" "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $T" $F/dicom-web/studies)" "200"
ok "...and is useless on the internet listener (401)" "$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $T" $G/dicom-web/studies)" "401"
ok "intranet: whole DICOM files are available to staff (Weasis needs them)" "$(code $F $V GET /dicom-web/studies/1.2.3/series/4.5/instances/6.7)" "200"
W0='/wado?requestType=WADO&studyUID=1&seriesUID=2&objectUID=3'
ok "intranet: WADO-URI DICOM file for staff" "$(code $F $V GET "$W0")" "200"
for path in servers peers info; do ok "DICOMweb proxy blocks /dicom-web/$path" "$(code $F $V GET /dicom-web/$path)" "404"; done
ok "not signed in: intranet DICOMweb 401" "$(curl -s -o /dev/null -w '%{http_code}' $F/dicom-web/studies)" "401"
ok "another web site cannot use the staff API with the session cookie (Sec-Fetch-Site)" "$(code $F $V GET /api/me -H 'Sec-Fetch-Site: cross-site')" "403"
ok "...not even a site next door on another port (same-site)" "$(code $F $V GET /dicom-web/studies -H 'Sec-Fetch-Site: same-site')" "403"
ok "...the portal's own page can" "$(code $F $V GET /api/me -H 'Sec-Fetch-Site: same-origin')" "200"
ok "...and so can an address typed by hand" "$(code $F $V GET /api/me -H 'Sec-Fetch-Site: none')" "200"
ok "...and a link from elsewhere still opens the portal's page" "$(code $F $V GET / -H 'Sec-Fetch-Site: cross-site')" "200"
curl -s -D gz.h -o gz.body -H 'Accept-Encoding: gzip, deflate, br' $F/static/app.js
has "app.js is sent compressed to browsers that accept gzip" "$(cat gz.h)" "content-encoding: gzip"
ok "...at less than a third of its size" "$(( $(wc -c < gz.body) * 3 < $(wc -c < "$ROOT/static/app.js") ))" "1"
ok "...and it unpacks to exactly the file" "$(gzip -dc gz.body | cmp -s - "$ROOT/static/app.js" && echo same)" "same"
GZ_ETAG=$(grep -i '^etag' gz.h | cut -d' ' -f2 | tr -d '\r')
ok "...with its own ETag, which gives a 304 next time" "$(curl -s -o /dev/null -w '%{http_code}' -H 'Accept-Encoding: gzip' -H "If-None-Match: $GZ_ETAG" $F/static/app.js)" "304"
hasnt "a client that does not accept gzip gets the plain file" "$(curl -s -D - -o /dev/null $F/static/app.js)" "content-encoding"
hasnt "...nor one that refuses it (gzip;q=0)" "$(curl -s -D - -o /dev/null -H 'Accept-Encoding: gzip;q=0' $F/static/app.js)" "content-encoding"
has "the Spanish dictionary is compressed too, on the internet listener as well" "$(curl -s -D - -o /dev/null -H 'Accept-Encoding: gzip' $G/static/i18n/es.json)" "content-encoding: gzip"
has "the data addresses cannot be embedded by other sites (Cross-Origin-Resource-Policy)" "$(curl -s -D - -o /dev/null -H "Cookie: portal_session=$V" $F/api/me)" "cross-origin-resource-policy: same-origin"
ok "intranet: the browser viewer page is served to staff" "$(code $F $V GET '/ohif/viewer?StudyInstanceUIDs=1.2.3')" "200"

echo "== sharing needs the public address first (Settings > Share links)"
ok "the UI is told sharing is not set up" "$(body $F $SH /api/me | py "d['features']['share']['configured']")" "False"
OUT=$(mkshare $SH '{}')
has "creating a link before that is refused with an explanation" "$OUT" "Sharing is not set up"
ok "...as a 400" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{}')" "400"
ok "validation: the address must be http(s)" "$(put $A '{"share_public_url":"ftp://pacs.example.com"}' | tail -1)" "400"
ok "validation: no spaces or odd characters in the address" "$(put $A '{"share_public_url":"https://pacs example.com/<x>"}' | tail -1)" "400"
ok "validation: default validity may not exceed the maximum" "$(put $A '{"share_default_hours":100,"share_max_hours":50}' | tail -1)" "400"
ok "validation: validity range is 1-8760 hours" "$(put $A '{"share_max_hours":9000}' | tail -1)" "400"
ok "validation: default downloads may not exceed the maximum" "$(put $A '{"share_default_downloads":5,"share_max_downloads":3}' | tail -1)" "400"
ok "validation: download counts are limited to 1000" "$(put $A '{"share_max_downloads":5000}' | tail -1)" "400"
ok "validation: non-admins cannot change it" "$(code $F $SH PUT /api/admin/settings -H "$J" -d '{"share_public_url":"https://evil.example.com"}')" "403"
ok "the shipped defaults: 48 hours, 1 download" "$(body $F $A /api/admin/settings | py "str(d['settings']['share_default_hours'])+' '+str(d['settings']['share_default_downloads'])")" "48 1"
ok "an administrator enters the public address (trailing slash is trimmed)" "$(put $A '{"share_public_url":"https://pacs.example.com/"}' | tail -1)" "200"
ok "...saved without the slash" "$(body $F $A /api/admin/settings | py "d['settings']['share_public_url']")" "https://pacs.example.com"
# Two administrators: a page opened before the other one saved cannot undo their change.
REV=$(body $F $A /api/admin/settings | py "d['revision']")
NAME_BEFORE=$(body $F $A /api/admin/settings | py "json.dumps(d['settings']['portal_name'])")
ok "a save with the revision the page was given is accepted" "$(put $A "{\"revision\":\"$REV\",\"portal_name\":\"Revision test\"}" | tail -1)" "200"
ok "...a second save from the same old page is refused (409)" "$(put $A "{\"revision\":\"$REV\",\"portal_name\":\"Stale page\"}" | tail -1)" "409"
ok "...and changed nothing" "$(body $F $A /api/admin/settings | py "d['settings']['portal_name']")" "Revision test"
put $A "{\"portal_name\":$NAME_BEFORE}" > /dev/null
ok "the UI is told sharing is ready" "$(body $F $SH /api/me | py "d['features']['share']['configured']")" "True"

echo "== creating invitation links (intranet)"
put $A '{"share_keep_passwords":false}' > /dev/null   # passwords shown only once: only a hash is stored
newlink L1 $SH '{}'
ok "default validity: 48 hours" "$(echo "$L1_JSON" | py "d['hours']")" "48"
ok "default downloads: 1" "$(echo "$L1_JSON" | py "d['max_downloads']")" "1"
ok "it expires in 48 hours from now" "$(echo "$L1_JSON" | py "172700 < d['expires_at']-int(__import__('time').time()) <= 172800")" "True"
ok "the link is <public address>/s/<48 hex characters>" "$(echo "$L1_JSON" | py "bool(__import__('re').fullmatch(r'https://pacs\.example\.com/s/[0-9a-f]{48}', d['url']))")" "True"
ok "the password is 3 groups of 4 readable characters" "$(echo "$L1_PW" | grep -Ec '^[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}$')" "1"
ok "no two links share a token" "$([ "$L1_TOKEN" != "$(mkshare $SH '{}' | py "d['url'].rsplit('/s/',1)[1]")" ] && echo different)" "different"
HASH=$(sqlval "select password_hash from shares where id=$L1_ID")
ok "the password is stored only as an Argon2 hash" "${HASH:0:9}" '$argon2id'
ok "the plain password is nowhere in the database files" "$(python3 - "$WORK" "$L1_PW" <<'PY'
import sys, glob
work, pw = sys.argv[1], sys.argv[2]
data = b"".join(open(f, "rb").read() for f in glob.glob(work + "/portal.db*"))
print("FOUND" if pw.encode() in data or pw.replace("-", "").encode() in data else "absent")
PY
)" "absent"
ok "...and it cannot be shown again (409)" "$(code $F $SH POST /api/shares/$L1_ID/password)" "409"
ok "...nor offered in the list" "$(body $F $SH /api/shares | py "[s['password_available'] for s in d if s['id']==$L1_ID][0]")" "False"

echo "== showing a link's password again (Settings > Share links, on by default)"
put $A '{"share_keep_passwords":true}' > /dev/null
newlink K1 $SH '{}'
ok "the creation says the password is kept" "$(echo "$K1_JSON" | py "d['password_kept']")" "True"
ok "the list offers it, without the password itself" "$(body $F $SH /api/shares | py "[s['password_available'] for s in d if s['id']==$K1_ID][0]")" "True"
hasnt "...the list never contains a password" "$(body $F $A /api/shares)" "$K1_PW"
ok "its creator sees it again" "$(body $F $SH /api/shares/$K1_ID/password -X POST | py "d['password']")" "$K1_PW"
ok "an administrator too" "$(body $F $A /api/shares/$K1_ID/password -X POST | py "d['password']")" "$K1_PW"
ok "another person with the share permission cannot (403)" "$(code $F $SH2 POST /api/shares/$K1_ID/password)" "403"
ok "a user without the share permission cannot (403)" "$(code $F $V POST /api/shares/$K1_ID/password)" "403"
ok "it needs the CSRF header (403)" "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "Cookie: portal_session=$SH" $F/api/shares/$K1_ID/password)" "403"
ok "it is not on the internet listener (404)" "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$H" -H "Cookie: portal_session=$SH" $G/api/shares/$K1_ID/password | sed 's/405/404/')" "404"
has "every time is in the audit log" "$(body $F $A '/api/admin/audit?limit=20')" "share_password_shown"
ok "the kept password still opens the link" "$(unlock_code $K1_TOKEN "$K1_PW")" "200"
code $F $SH POST /api/shares/$K1_ID/revoke > /dev/null
ok "revoked: it cannot be shown any more (409)" "$(code $F $SH POST /api/shares/$K1_ID/password)" "409"
ok "...and the copy is erased from the database" "$(sqlval "select password_copy is null from shares where id=$K1_ID")" "1"
newlink K2 $SH '{}'
OUT=$(put $A '{"share_keep_passwords":false}')
has "switching it off erases every kept copy" "$OUT" "kept share link passwords were erased"
ok "...and nothing can be shown (409)" "$(code $F $SH POST /api/shares/$K2_ID/password)" "409"
put $A '{"share_keep_passwords":true}' > /dev/null
ok "...not even when switched back on: the copy is gone (409)" "$(code $F $SH POST /api/shares/$K2_ID/password)" "409"
NEWPW=$(body $F $SH /api/shares/$K2_ID -X PUT -H "$J" -d '{"new_password":true}' | py "d['password']")
ok "...but the link can be given a new password, kept from then on" "$(body $F $SH /api/shares/$K2_ID/password -X POST | py "d['password']")" "$NEWPW"
ok "the old password no longer opens it" "$(unlock_code $K2_TOKEN "$K2_PW")" "400"
ok "the new one does" "$(unlock_code $K2_TOKEN "$NEWPW")" "200"

echo "== changing a link: more time, more downloads, the note"
newlink E1 $SH '{"hours":2,"downloads":1,"note":"first"}'
ok "more time: 100 hours from now" "$(code $F $SH PUT /api/shares/$E1_ID -H "$J" -d '{"hours":100}')" "200"
ok "...is saved" "$(body $F $SH /api/shares | py "[round((s['expires_at']-__import__('time').time())/3600) for s in d if s['id']==$E1_ID][0]")" "100"
ok "more downloads: 5 left from now on" "$(code $F $SH PUT /api/shares/$E1_ID -H "$J" -d '{"downloads_left":5}')" "200"
ok "...is saved (used + left)" "$(body $F $SH /api/shares | py "[s['max_downloads']-s['downloads_used'] for s in d if s['id']==$E1_ID][0]")" "5"
code $F $SH PUT /api/shares/$E1_ID -H "$J" -d '{"note":"second opinion"}' > /dev/null
ok "the note" "$(body $F $SH /api/shares | py "[s['note'] for s in d if s['id']==$E1_ID][0]")" "second opinion"
ok "the password is unchanged by that" "$(unlock_code $E1_TOKEN "$E1_PW")" "200"
ok "beyond the maximum validity (400)" "$(code $F $SH PUT /api/shares/$E1_ID -H "$J" -d '{"hours":721}')" "400"
ok "beyond the maximum downloads (400)" "$(code $F $SH PUT /api/shares/$E1_ID -H "$J" -d '{"downloads_left":21}')" "400"
ok "another person with the share permission cannot (403)" "$(code $F $SH2 PUT /api/shares/$E1_ID -H "$J" -d '{"hours":5}')" "403"
ok "an administrator can" "$(code $F $A PUT /api/shares/$E1_ID -H "$J" -d '{"hours":5}')" "200"
has "it is in the audit log" "$(body $F $A '/api/admin/audit?limit=10')" "share_updated"
code $F $SH POST /api/shares/$E1_ID/revoke > /dev/null
ok "a revoked link cannot be changed (409)" "$(code $F $SH PUT /api/shares/$E1_ID -H "$J" -d '{"hours":5}')" "409"
ok "the time can be given in minutes (2 days 3 hours 20 minutes)" "$(mkshare $SH '{"minutes":3080}' | py "d['minutes']")" "3080"
ok "...at least 1 minute (400)" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"minutes":0}')" "400"
ok "...at most the maximum, 30 days (400)" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"minutes":43201}')" "400"

echo "== sending share invitations by email (Settings > Email; tests/mock_smtp.py keeps what it receives)"
# lastmail -> the text of the newest email the fake mail server received
lastmail() { python3 - "$WORK/mail" <<'PY'
import sys, glob
from email import message_from_bytes, policy
newest = sorted(glob.glob(sys.argv[1] + "/*.eml"))[-1]
print(message_from_bytes(open(newest, "rb").read(), policy=policy.default).get_body(("plain",)).get_content())
PY
}
ok "no mail server: the Share window is told" "$(body $F $SH /api/me | py "d['features']['share']['email']")" "False"
ok "...and asking for an email is refused (400)" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"email":{"to":"guest@example.org"}}')" "400"
ok "a mail server needs a sender (400)" "$(put $A '{"smtp_host":"127.0.0.1"}' | tail -1)" "400"
ok "signing in to it without encryption is refused (400)" "$(put $A '{"smtp_host":"127.0.0.1","smtp_port":18025,"smtp_security":"none","smtp_from":"Demo PACS <pacs@example.com>","smtp_username":"mailer","smtp_password":"MailPass123"}' | tail -1)" "400"
put $A '{"smtp_host":"127.0.0.1","smtp_port":18025,"smtp_security":"starttls","smtp_from":"Demo PACS <pacs@example.com>","smtp_username":"mailer","smtp_password":"MailPass123"}' > /dev/null
ok "the mail server password is never sent back" "$(body $F $A /api/admin/settings | py "('smtp_password' in d['settings'], d['settings']['smtp_password_set'])")" "(False, True)"
ok "...nor sent to another mail server without typing it again (400)" "$(put $A '{"smtp_host":"mail.attacker.example"}' | tail -1)" "400"
ok "...and nothing was saved" "$(body $F $A /api/admin/settings | py "d['settings']['smtp_host']")" "127.0.0.1"
echo "== email through Microsoft 365 (OAuth 2.0, client credentials)"
TOKEN_URL=http://127.0.0.1:18042/__mock/oauth/token
M365='{"smtp_auth":"microsoft365","smtp_username":"pacs@example.com","smtp_oauth_tenant":"contoso.onmicrosoft.com","smtp_oauth_client_id":"11111111-2222-3333-4444-555555555555","smtp_oauth_token_url":"'$TOKEN_URL'"'
ok "Microsoft 365 needs a client secret (400)" "$(put $A "$M365}" | tail -1)" "400"
ok "...and a mailbox as user name (400)" "$(put $A "${M365/pacs@example.com/pacs},\"smtp_oauth_client_secret\":\"x\"}" | tail -1)" "400"
ok "...and encryption (400)" "$(put $A "$M365,\"smtp_oauth_client_secret\":\"x\",\"smtp_security\":\"none\"}" | tail -1)" "400"
ok "saved with a wrong secret" "$(put $A "$M365,\"smtp_oauth_client_secret\":\"wrong-secret\"}" | tail -1)" "200"
ok "the client secret is never sent back" "$(body $F $A /api/admin/settings | py "('smtp_oauth_client_secret' in d['settings'], d['settings']['smtp_oauth_client_secret_set'])")" "(False, True)"
has "a wrong secret: the test email says what to fix" "$(body $F $A /api/admin/email/test -X POST -H "$J" -d '{"to":"admin@example.org"}' | py "d['message']")" "Value, not its Secret ID"
put $A '{"smtp_oauth_client_secret":"good-secret"}' > /dev/null
OUT=$(body $F $A /api/admin/email/test -X POST -H "$J" -d '{"to":"admin@example.org"}' | py "d['message']")
has "the right secret: the token is accepted, the mail server is next (the fake one has no TLS)" "$OUT" "The mail server (127.0.0.1:18025)"
body $F $A /api/admin/email/test -X POST -H "$J" -d '{"to":"admin@example.org"}' > /dev/null
REQS=$(curl -s -X POST http://127.0.0.1:18042/__mock/oauth/requests)
ok "the token request: client credentials, for Exchange Online" "$(echo "$REQS" | py "(d[-1]['grant_type'], d[-1]['client_id'], d[-1]['scope'])")" "('client_credentials', '11111111-2222-3333-4444-555555555555', 'https://outlook.office365.com/.default')"
ok "...and the token is reused for the next email (one request for two emails)" "$(echo "$REQS" | py "len(d)")" "2"
put $A '{"smtp_auth":"password","smtp_username":"mailer"}' > /dev/null
# The fake mail server has no encryption: from here on it is used as a relay without sign-in.
put $A '{"smtp_security":"none","smtp_username":"","email_footer":"1 High Street"}' > /dev/null
ok "now the Share window offers email" "$(body $F $SH /api/me | py "d['features']['share']['email']")" "True"
ok "a test email (administrators)" "$(body $F $A /api/admin/email/test -X POST -H "$J" -d '{"to":"admin@example.org"}' | py "d['ok']")" "True"
has "...arrives" "$(tail -1 $WORK/mail/mail.log)" "test email"
ok "...not for others (403)" "$(code $F $SH POST /api/admin/email/test -H "$J" -d '{"to":"a@example.org"}')" "403"
BEFORE=$(body $F $SH /api/shares | py "len(d)")
ok "a bad address is refused (400)" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"email":{"to":"not an address"}}')" "400"
ok "...before anything is created" "$(body $F $SH /api/shares | py "len(d)")" "$BEFORE"
M1=$(mkshare $SH '{"minutes":3080,"downloads":2,"email":{"to":"Dr Who <who@example.org>","message":"Second opinion please"}}')
ok "created and emailed" "$(echo "$M1" | py "(d['email']['sent'], d['email']['to'])")" "(True, 'who@example.org')"
MAIL=$(lastmail)
has "the email has the link" "$MAIL" "$(echo "$M1" | py "d['url']")"
has "...how long it works" "$MAIL" "2 days 3 hours 20 minutes"
has "...the downloads" "$MAIL" "download it 2 times"
has "...the message" "$MAIL" "Second opinion please"
has "...the text of Settings > Email" "$MAIL" "1 High Street"
hasnt "...and not the password" "$MAIL" "$(echo "$M1" | py "d['password']")"
has "...which it says comes separately" "$MAIL" "given to you separately"
has "the recipient is right" "$(tail -1 $WORK/mail/mail.log)" "who@example.org"
M2=$(mkshare $SH '{"email":{"to":"a@example.org","include_password":true}}')
M2PW=$(echo "$M2" | py "d['password']"); M2ID=$(echo "$M2" | py "d['id']")
has "the password only when asked for" "$(lastmail)" "Password: $M2PW"
ok "editing a link and emailing the update" "$(body $F $SH /api/shares/$M2ID -X PUT -H "$J" -d '{"minutes":90,"email":{"to":"a@example.org","include_password":true}}' | py "d['email']['sent']")" "True"
MAIL=$(lastmail)
has "...it says it was updated" "$MAIL" "has updated your link"
has "...with the new time" "$MAIL" "1 hour 30 minutes"
has "...and the kept password" "$MAIL" "Password: $M2PW"
# The password in a separate email (Settings > Share links): the link's email, then the password's.
nthmail() { python3 - "$WORK/mail" "$1" <<'PY'
import sys, glob
from email import message_from_bytes, policy
files = sorted(glob.glob(sys.argv[1] + "/*.eml"))
m = message_from_bytes(open(files[int(sys.argv[2])], "rb").read(), policy=policy.default)
print(m["Subject"]); print(m.get_body(("plain",)).get_content())
PY
}
put $A '{"share_email_split_password":true}' > /dev/null
C0=$(ls "$WORK"/mail/*.eml | wc -l)
M3=$(mkshare $SH '{"email":{"to":"a@example.org","include_password":true}}')
M3PW=$(echo "$M3" | py "d['password']"); M3URL=$(echo "$M3" | py "d['url']")
ok "password in a separate email: two emails, both sent" "$(echo "$M3" | py "(d['email']['sent'], d['email']['password_email']['sent'])")/$(( $(ls "$WORK"/mail/*.eml | wc -l) - C0 ))" "(True, True)/2"
LINKMAIL=$(nthmail -2); PWMAIL=$(nthmail -1)
has "...the first has the link" "$LINKMAIL" "$M3URL"
hasnt "...but not the password" "$LINKMAIL" "$M3PW"
has "...and says it comes in another email" "$LINKMAIL" "comes in a separate email"
has "...the second has the password" "$PWMAIL" "$M3PW"
hasnt "...but not the link" "$PWMAIL" "$M3URL"
has "...and is in the audit log" "$(body $F $A /api/admin/audit)" "share_password_emailed"
C0=$(ls "$WORK"/mail/*.eml | wc -l)
ok "...without the password asked for: one email only" "$(mkshare $SH '{"email":{"to":"a@example.org"}}' | py "'password_email' in d['email']")/$(( $(ls "$WORK"/mail/*.eml | wc -l) - C0 ))" "False/1"
put $A '{"share_email_split_password":false}' > /dev/null
put $A '{"language":"es"}' > /dev/null
ok "with the portal in Spanish (Settings > Appearance)..." "$(body $F $SH /api/shares/$M2ID -X PUT -H "$J" -d '{"email":{"to":"a@example.org"}}' | py "d['email']['sent']")" "True"
MAIL=$(lastmail)
has "...the email is in Spanish" "$MAIL" "ha actualizado su enlace a un estudio de imagen compartido"
has "...the password part too" "$MAIL" "Se le facilitará por separado"
put $A '{"language":"en"}' > /dev/null
has "every email is in the audit log" "$(body $F $A '/api/admin/audit?limit=20')" "share_emailed"
ok "at most 30 invitation emails per person and per hour (429)" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d "{\"email\":{\"to\":\"$(python3 -c "print(','.join(f'p{i}@example.org' for i in range(10)))")\"}}" > /dev/null; code $F $SH POST /api/studies/$SID/share -H "$J" -d "{\"email\":{\"to\":\"$(python3 -c "print(','.join(f'q{i}@example.org' for i in range(10)))")\"}}" > /dev/null; code $F $SH POST /api/studies/$SID/share -H "$J" -d "{\"email\":{\"to\":\"$(python3 -c "print(','.join(f'r{i}@example.org' for i in range(10)))")\"}}")" "429"
put $A '{"smtp_port":18026}' > /dev/null   # nothing listens there
M3=$(mkshare $SH '{"email":{"to":"b@example.org"}}')
ok "mail server down: the link is still created, the answer says the email was not sent" "$(echo "$M3" | py "(bool(d['url']), d['email']['sent'], bool(d['email']['error']))")" "(True, False, True)"
put $A '{"smtp_host":""}' > /dev/null
ok "a user without the share permission cannot create links (403)" "$(code $F $V POST /api/studies/$SID/share -H "$J" -d '{}')" "403"
ok "a read-only user cannot either" "$(code $F $RD POST /api/studies/$SID/share -H "$J" -d '{}')" "403"
ok "not signed in: 401" "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "$H" -H "$J" -d '{}' $F/api/studies/$SID/share)" "401"
ok "validity: 0 hours -> 400" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"hours":0}')" "400"
ok "validity above the maximum (720 h) -> 400" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"hours":721}')" "400"
ok "downloads above the maximum (20) -> 400" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"downloads":21}')" "400"
ok "an unknown study -> 404" "$(code $F $SH POST /api/studies/ffffffff-ffffffff-ffffffff-ffffffff-ffffffff/share -H "$J" -d '{}')" "404"
ok "an invalid study id -> 400" "$(code $F $SH POST '/api/studies/..%2Fsystem/share' -H "$J" -d '{}')" "400"
ok "creating a link needs the CSRF header (403)" "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "Cookie: portal_session=$SH" -H "$J" -d '{}' $F/api/studies/$SID/share)" "403"
ok "creator sees their links" "$(body $F $SH /api/shares | py "len(d) >= 2")" "True"
ok "another sharer does not see them" "$(body $F $SH2 /api/shares | py "len(d)")" "0"
ok "an administrator sees everyone's" "$(body $F $A /api/shares | py "len(d) >= 2")" "True"
ok "the list gives the link but never the password" "$(body $F $SH /api/shares | py "any('password' in s for s in d) or any(v in json.dumps(d) for v in ('$L1_PW', '$L1_PW'.replace('-', '')))")" "False"
ok "a status is shown for each link" "$(body $F $SH /api/shares | py "d[-1]['status']")" "active"
has "the audit log records who shared what" "$(body $F $A '/api/admin/audit?limit=300')" "share_created"
hasnt "...but never the password" "$(body $F $A '/api/admin/audit?limit=300')" "$L1_PW"

echo "== a guest opens the link: the password comes first"
PAGE=$(curl -s $G/s/$L1_TOKEN)
has "the invitation page is served on the internet listener" "$PAGE" "<title>"
has "...and tells search engines to stay away" "$PAGE" "noindex"
hasnt "...with no patient data in it" "$PAGE" "DOE"
has "...and a strict content policy" "$(curl -sI $G/s/$L1_TOKEN)" "script-src 'self'"
ok "the same page for any address (the script decides what to show)" "$(curl -s -o /dev/null -w '%{http_code}' $G/s/not-a-token)" "200"
ok "status before the password: locked" "$(curl -s $G/api/share/$L1_TOKEN/status | py "d['state']")" "locked"
ok "status of an unknown link: unavailable" "$(curl -s $G/api/share/$(printf 'a%.0s' $(seq 1 48))/status | py "d['state']")" "unavailable"
ok "status of a malformed link: unavailable" "$(curl -s $G/api/share/zzz/status | py "d['state']")" "unavailable"
ok "study details without the password: 401" "$(gcode '' GET /api/share/$L1_TOKEN/study)" "401"
ok "download without the password: 401" "$(gcode '' GET /api/share/$L1_TOKEN/download)" "401"
ok "a wrong password: 400" "$(unlock_code $L1_TOKEN WRNG-WRNG-WRNG -H 'CF-Connecting-IP: 10.1.1.1')" "400"
ok "an empty password: 400" "$(unlock_code $L1_TOKEN '' -H 'CF-Connecting-IP: 10.1.1.2')" "400"
ok "unlocking needs the CSRF header (403)" "$(curl -s -o /dev/null -w '%{http_code}' -H "$J" -d "{\"password\":\"$L1_PW\"}" $G/api/share/$L1_TOKEN/unlock)" "403"
ok "an unknown link cannot be unlocked (400, same answer as a wrong password)" "$(unlock_code $(printf 'b%.0s' $(seq 1 48)) "$L1_PW" -H 'CF-Connecting-IP: 10.1.1.3')" "400"
GC=$(unlock $L1_TOKEN "$(echo "$L1_PW" | tr 'A-Z' 'a-z' | tr -d '-')")
ok "the password is accepted typed in lower case, without dashes" "$([ -n "$GC" ] && echo cookie)" "cookie"
HDR=$(curl -s -D - -o /dev/null -H "$H" -H "$J" -d "{\"password\":\"$L1_PW\"}" $G/api/share/$L1_TOKEN/unlock)
has "the guest cookie is HttpOnly" "$HDR" "HttpOnly"
has "...SameSite" "$HDR" "SameSite=Lax"
has "...and lasts at most 12 hours" "$HDR" "Max-Age=43200"
ok "status after the password: open" "$(gbody $GC /api/share/$L1_TOKEN/status | py "d['state']")" "open"
ok "the cookie of this link does not open another one" "$(gcode $GC GET /api/share/$(printf 'c%.0s' $(seq 1 48))/study)" "401"
ok "a made-up cookie opens nothing" "$(gcode deadbeefdeadbeefdeadbeefdeadbeef GET /api/share/$L1_TOKEN/study)" "401"
ok "the guest cookie is no staff session on the intranet" "$(curl -s -o /dev/null -w '%{http_code}' -H "Cookie: share_session=$GC" $F/api/me)" "401"
ok "...nor for the intranet viewer proxy" "$(curl -s -o /dev/null -w '%{http_code}' -H "Cookie: share_session=$GC" $F/dicom-web/studies)" "401"

echo "== what the guest sees: study, series, countdown, downloads left"
ST_AT=$(date +%s); ST=$(gbody $GC /api/share/$L1_TOKEN/study)   # ST_AT: when it was asked
ok "patient name" "$(echo "$ST" | py "d['patient']['name']")" "DOE^JOHN"
ok "patient id" "$(echo "$ST" | py "d['patient']['id']")" "P-001"
ok "study date and description" "$(echo "$ST" | py "d['study']['date']+' '+d['study']['description'][:8]")" "20240517 CT CHEST"
ok "modalities of the study" "$(echo "$ST" | py "','.join(d['study']['modalities'])")" "CT,SR"
ok "two series, in series-number order, with their image counts" "$(echo "$ST" | py "';'.join(s['modality']+':'+str(s['images']) for s in d['series'])")" "CT:3;SR:5"
# The counts come from Orthanc (NumberOfSeriesRelatedInstances), not from a list of every image's ID.
ok "...read with one search for the study's series, without the image lists" "$(grep '"ParentStudy"' $WORK/find.log | tail -1 | py "(d['Level'], 'Children' in d['ResponseContent'], d['RequestedTags'])")" "('Series', False, ['NumberOfSeriesRelatedInstances'])"
ok "series details: number, description, body part" "$(echo "$ST" | py "d['series'][0]['number']+' '+d['series'][0]['description']+' '+d['series'][0]['body_part']")" "2 Chest 1mm CHEST"
ok "the server's clock is given, so the countdown does not depend on the guest's clock" "$(echo "$ST" | py "abs(d['now']-$ST_AT) < 5")" "True"
ok "remaining time is about 48 hours" "$(echo "$ST" | py "172700 < d['expires_at']-d['now'] <= 172800")" "True"
ok "downloads: 1 allowed, 0 used, 1 left" "$(echo "$ST" | py "str(d['downloads']['max'])+'/'+str(d['downloads']['used'])+'/'+str(d['downloads']['left'])")" "1/0/1"
ok "the online viewer is available and points at this study" "$(echo "$ST" | py "str(d['viewer']['available'])+' '+d['viewer']['url']")" "True /ohif/viewer?StudyInstanceUIDs=$UID_"
hasnt "no Orthanc internals are exposed (ids, paths)" "$ST" "aaaaaaaa-bbbbbbbb"
has "guest API answers are never cached" "$(curl -sI -H "Cookie: share_session=$GC" $G/api/share/$L1_TOKEN/study)" "cache-control: no-store"
SOON=$((($(date +%s))+90)); sql "update shares set expires_at=$SOON where id=$L1_ID"
ok "the countdown follows the database: about 90 seconds left" "$(gbody $GC /api/share/$L1_TOKEN/study | py "80 <= d['expires_at']-d['now'] <= 90")" "True"
sql "update shares set expires_at=$(($(date +%s)+172800)) where id=$L1_ID"

echo "== the viewer: the guest sees ONLY the shared study, and never whole DICOM files"
D="/dicom-web"
ok "OHIF page is served with the guest cookie" "$(gcode $GC GET "/ohif/viewer?StudyInstanceUIDs=$UID_")" "200"
ok "OHIF assets too" "$(gcode $GC GET /ohif/app.js)" "200"
ok "a search narrowed to the shared study" "$(gcode $GC GET "$D/studies?StudyInstanceUID=$UID_")" "200"
ok "...also with the DICOM tag form" "$(gcode $GC GET "$D/studies?0020000D=$UID_")" "200"
ok "a series search narrowed to the shared study" "$(gcode $GC GET "$D/series?StudyInstanceUID=$UID_")" "200"
ok "an unfiltered study search would list the whole archive: 403" "$(gcode $GC GET "$D/studies?limit=1")" "403"
ok "an unfiltered series search: 403" "$(gcode $GC GET "$D/series?limit=5")" "403"
ok "an unfiltered instance search: 403" "$(gcode $GC GET "$D/instances?limit=5")" "403"
ok "a search for ANOTHER study: 403" "$(gcode $GC GET "$D/studies?StudyInstanceUID=9.9.9")" "403"
ok "a search naming the shared study AND another: 403" "$(gcode $GC GET "$D/studies?StudyInstanceUID=$UID_&StudyInstanceUID=9.9.9")" "403"
for path in series metadata instances series/4.5/instances series/4.5/metadata series/4.5/instances/6.7/metadata series/4.5/instances/6.7/frames/1 series/4.5/instances/6.7/rendered series/4.5/instances/6.7/thumbnail; do
  ok "guest: /dicom-web/studies/<shared>/$path (what a viewer needs) -> 200" "$(gcode $GC GET "$D/studies/$UID_/$path")" "200"; done
for path in "studies/$UID_" "studies/$UID_/series/4.5" "studies/$UID_/series/4.5/instances/6.7" "series/4.5" "instances/6.7"; do
  ok "guest: /dicom-web/$path (a whole DICOM file) -> 403" "$(gcode $GC GET "$D/$path")" "403"; done
for path in "studies/9.9.9/series" "studies/9.9.9/metadata" "studies/9.9.9/series/4.5/instances/6.7/frames/1" "studies/9.9.9/series/4.5/instances/6.7/rendered"; do
  ok "guest: another study ($path) -> 403" "$(gcode $GC GET "$D/$path")" "403"; done
ok "guest: the DICOMweb plugin's other resources stay blocked (404)" "$(gcode $GC GET "$D/servers")" "404"
has "the refusal explains itself" "$(gbody $GC "$D/studies/$UID_")" "only gives access to the shared study"
W="/wado?requestType=WADO&studyUID=$UID_&seriesUID=2&objectUID=3"
ok "guest: WADO-URI without a picture type (= a DICOM file) -> 403" "$(gcode $GC GET "$W")" "403"
ok "guest: WADO-URI asking for application/dicom -> 403" "$(gcode $GC GET "$W&contentType=application/dicom")" "403"
ok "guest: WADO-URI asking for a JPEG of the shared study -> 200" "$(gcode $GC GET "$W&contentType=image/jpeg")" "200"
ok "guest: ...URL-encoded type -> 200" "$(gcode $GC GET "$W&contentType=image%2Fjpeg")" "200"
ok "guest: a list mixing picture and DICOM -> 403" "$(gcode $GC GET "$W&contentType=image/jpeg,application/dicom")" "403"
ok "guest: a second contentType smuggling DICOM -> 403" "$(gcode $GC GET "$W&contentType=image/jpeg&contentType=application/dicom")" "403"
ok "guest: a picture of ANOTHER study -> 403" "$(gcode $GC GET "/wado?requestType=WADO&studyUID=9.9.9&seriesUID=2&objectUID=3&contentType=image/jpeg")" "403"
echo "== ...and the series and images it names must really be part of the shared study (asked to Orthanc)"
ok "guest: a series of ANOTHER study written under the shared one -> 403" "$(gcode $GC GET "$D/studies/$UID_/series/8.8.8/metadata")" "403"
ok "guest: an image of ANOTHER study under the shared one -> 403" "$(gcode $GC GET "$D/studies/$UID_/series/4.5/instances/8.8.9/frames/1")" "403"
ok "guest: a parameter name written with %-escapes (a second study in disguise) -> 403" "$(gcode $GC GET "$D/studies?StudyInstanceUID=$UID_&StudyInstance%55ID=9.9.9")" "403"
ok "guest: WADO-URI, an image of ANOTHER study with the shared study's UID -> 403" "$(gcode $GC GET "/wado?requestType=WADO&studyUID=$UID_&seriesUID=2&objectUID=8.8.7&contentType=image/jpeg")" "403"
ok "guest: WADO-URI without saying which image -> 403" "$(gcode $GC GET "/wado?requestType=WADO&studyUID=$UID_&contentType=image/jpeg")" "403"
ok "guest: WADO-URI with a wildcard for the image -> 403" "$(gcode $GC GET "/wado?requestType=WADO&studyUID=$UID_&objectUID=*&contentType=image/jpeg")" "403"
ok "guest: WADO-URI naming two images -> 403" "$(gcode $GC GET "/wado?requestType=WADO&studyUID=$UID_&objectUID=3&objectUID=8.8.7&contentType=image/jpeg")" "403"
ok "guest: ...an image of the shared study is still fine" "$(gcode $GC GET "/wado?requestType=WADO&studyUID=$UID_&objectUID=3&contentType=image/jpeg")" "200"
has "...what was asked: is this image in the shared study" "$(tail -3 find.log)" "8.8.7"
before=$(wc -l < find.log)
for i in 6.7 6.8 3; do for f in 1 2; do gcode $GC GET "$D/studies/$UID_/series/7.7/instances/$i/frames/$f" > /dev/null; done; done
ok "guest: the images of a series are checked with ONE question to Orthanc (not one per image or frame)" "$(( $(wc -l < find.log) - before ))" "1"
ok "...and they are all served" "$(gcode $GC GET "$D/studies/$UID_/series/7.7/instances/6.8/frames/3")" "200"
ok "...an image not in that list is still asked about on its own" "$(gcode $GC GET "$D/studies/$UID_/series/7.7/instances/6.9/frames/1")$(( $(wc -l < find.log) - before ))" "2002"
echo "== only the portal's own pages may use its data addresses (Sec-Fetch-Site)"
ok "guest: another web site cannot use up a download" "$(gcode $GC GET /api/share/$L1_TOKEN/download -H 'Sec-Fetch-Site: cross-site')" "403"
ok "guest: ...nor load the images" "$(gcode $GC GET "$D/studies/$UID_/series" -H 'Sec-Fetch-Site: cross-site')" "403"
ok "guest: the portal's own page can" "$(gcode $GC GET "$D/studies/$UID_/series" -H 'Sec-Fetch-Site: same-origin')" "200"
ok "guest: a link from elsewhere still opens the invitation page" "$(gcode $GC GET /s/$L1_TOKEN -H 'Sec-Fetch-Site: cross-site')" "200"
hasnt "the guest's cookie is never forwarded to Orthanc" "$(cat proxy.log)" "share_session"
hasnt "...nor any staff cookie" "$(cat proxy.log)" "portal_session"

echo "== downloading the study as a ZIP: counted, and the last one is the last one"
curl -s -D d1.h -o d1.zip -H "Cookie: share_session=$GC" -H "$H" $G/api/share/$L1_TOKEN/download
has "the first download is a ZIP" "$(cat d1.h)" "application/zip"
has "...named after the patient and the study date" "$(cat d1.h)" "P-001_20240517.zip"
ok "...and it has content" "$([ $(stat -c %s d1.zip) -gt 1000 ] && echo yes)" "yes"
ok "downloads now: 1 used, 0 left" "$(gbody $GC /api/share/$L1_TOKEN/study | py "str(d['downloads']['used'])+'/'+str(d['downloads']['left'])")" "1/0"
OUT=$(gbody $GC /api/share/$L1_TOKEN/download -w ' [%{http_code}]')
has "the second download is refused (403)" "$OUT" "\[403\]"
has "...and the guest is told they can still look at the study online" "$OUT" "still look at the study online"
ok "downloads stay at 1 used" "$(gbody $GC /api/share/$L1_TOKEN/study | py "d['downloads']['used']")" "1"
ok "running out of downloads does NOT stop the details" "$(gcode $GC GET /api/share/$L1_TOKEN/study)" "200"
ok "...nor the browser viewer" "$(gcode $GC GET "/ohif/viewer?StudyInstanceUIDs=$UID_")" "200"
ok "...nor the viewer's data" "$(gcode $GC GET "$D/studies/$UID_/metadata")" "200"
ok "...nor the viewer's pictures" "$(gcode $GC GET "$W&contentType=image/jpeg")" "200"
has "the audit log records the guest's download" "$(body $F $A '/api/admin/audit?limit=300')" "share_download"
ok "the staff list shows 1 of 1 downloads used and the visits" "$(body $F $SH /api/shares | py "[ str(s['downloads_used'])+'/'+str(s['max_downloads'])+'/'+str(s['access_count']>=2) for s in d if s['id']==$L1_ID][0]")" "1/1/True"

newlink L2 $SH '{"hours":24,"downloads":0,"note":"view only for Dr. Who"}'
ok "a link may be view-only (0 downloads), valid 24 hours" "$(echo "$L2_JSON" | py "str(d['hours'])+'/'+str(d['max_downloads'])")" "24/0"
G2=$(unlock $L2_TOKEN $L2_PW)
OUT=$(gbody $G2 /api/share/$L2_TOKEN/download -w ' [%{http_code}]')
has "download of a view-only link: 403" "$OUT" "\[403\]"
has "...explained" "$OUT" "not enabled"
ok "details show 0 downloads" "$(gbody $G2 /api/share/$L2_TOKEN/study | py "str(d['downloads']['max'])+'/'+str(d['downloads']['left'])")" "0/0"
ok "viewing works" "$(gcode $G2 GET "$D/studies/$UID_/metadata")" "200"
ok "the note is kept for the staff list" "$(body $F $SH /api/shares | py "[s['note'] for s in d if s['id']==$L2_ID][0]")" "view only for Dr. Who"

newlink L3 $SH '{"downloads":3}'
G3=$(unlock $L3_TOKEN $L3_PW); rm -f par*.out
# (a subshell: a bare `wait` would also wait for the fake Orthanc and the portal started by this script)
( for i in 1 2 3 4 5 6 7 8; do curl -s -o /dev/null -w "%{http_code}\n" -H "Cookie: share_session=$G3" -H "$H" $G/api/share/$L3_TOKEN/download > par$i.out & done; wait )
ok "8 simultaneous downloads of a link that allows 3: exactly 3 succeed" "$(cat par*.out | grep -c '^200$')" "3"
ok "...the other 5 are refused" "$(cat par*.out | grep -c '^403$')" "5"
ok "the counter is exactly 3" "$(gbody $G3 /api/share/$L3_TOKEN/study | py "str(d['downloads']['used'])+'/'+str(d['downloads']['left'])")" "3/0"

echo "== a guest can leave: Lock ends the session"
GX=$(unlock $L3_TOKEN $L3_PW)
ok "a fresh session works" "$(gcode $GX GET /api/share/$L3_TOKEN/study)" "200"
ok "locking" "$(gcode $GX POST /api/share/$L3_TOKEN/lock)" "200"
ok "...ends that session (401)" "$(gcode $GX GET /api/share/$L3_TOKEN/study)" "401"
ok "...and its viewer access" "$(gcode $GX GET "$D/studies/$UID_/metadata")" "401"
ok "the other session of the same link is not affected" "$(gcode $G3 GET /api/share/$L3_TOKEN/study)" "200"

echo "== guessing is throttled"
newlink L7 $SH '{}'
for i in 1 2 3 4 5; do unlock_code $L7_TOKEN "BAD$i-BAD$i-BAD$i" -H "CF-Connecting-IP: 10.2.0.$i" > /dev/null; done
ok "5 wrong passwords lock THAT link, even for the right password (429)" "$(unlock_code $L7_TOKEN $L7_PW -H 'CF-Connecting-IP: 10.2.0.99')" "429"
ok "other links are not affected" "$(unlock_code $L1_TOKEN $L1_PW -H 'CF-Connecting-IP: 10.2.0.99')" "200"
for i in $(seq 1 20); do unlock_code $(printf '%048x' $i) whatever -H 'CF-Connecting-IP: 7.7.7.7' > /dev/null; done
ok "an address that fails 20 times (guessing links) is locked out (429)" "$(unlock_code $L1_TOKEN $L1_PW -H 'CF-Connecting-IP: 7.7.7.7')" "429"
ok "another address is not affected" "$(unlock_code $L1_TOKEN $L1_PW -H 'CF-Connecting-IP: 8.8.8.8')" "200"
has "failed guesses are in the audit log" "$(body $F $A '/api/admin/audit?limit=300')" "share_unlock_failed"

echo "== when the time is up everything stops"
newlink L4 $SH '{"hours":1}'
ok "the shortest validity is 1 hour" "$(echo "$L4_JSON" | py "3500 < d['expires_at']-int(__import__('time').time()) <= 3600")" "True"
G4=$(unlock $L4_TOKEN $L4_PW)
ok "before the time is up it works" "$(gcode $G4 GET /api/share/$L4_TOKEN/study)" "200"
sql "update shares set expires_at=$(date +%s)-5 where id=$L4_ID"
ok "status: expired" "$(curl -s $G/api/share/$L4_TOKEN/status | py "d['state']")" "expired"
ok "details: 410 Gone" "$(gcode $G4 GET /api/share/$L4_TOKEN/study)" "410"
ok "download: 410" "$(gcode $G4 GET /api/share/$L4_TOKEN/download)" "410"
ok "the viewer's data: 410" "$(gcode $G4 GET "$D/studies/$UID_/metadata")" "410"
ok "the browser viewer: 410" "$(gcode $G4 GET "/ohif/viewer?StudyInstanceUIDs=$UID_")" "410"
ok "unlocking again: 410" "$(unlock_code $L4_TOKEN $L4_PW -H 'CF-Connecting-IP: 10.3.0.1')" "410"
ok "the staff list shows it as expired" "$(body $F $SH /api/shares | py "[s['status'] for s in d if s['id']==$L4_ID][0]")" "expired"

echo "== revoking a link"
newlink L5 $SH '{}'; newlink L6 $SH '{}'
G5=$(unlock $L5_TOKEN $L5_PW); G6=$(unlock $L6_TOKEN $L6_PW)
ok "another person with the share permission cannot revoke it (403)" "$(code $F $SH2 POST /api/shares/$L5_ID/revoke)" "403"
ok "a user without the share permission cannot (403)" "$(code $F $V POST /api/shares/$L5_ID/revoke)" "403"
ok "revoking needs the CSRF header (403)" "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "Cookie: portal_session=$SH" $F/api/shares/$L5_ID/revoke)" "403"
ok "an unknown link -> 404" "$(code $F $SH POST /api/shares/999999/revoke)" "404"
ok "the guest still works until it is revoked" "$(gcode $G5 GET /api/share/$L5_TOKEN/study)" "200"
ok "the creator revokes their link" "$(code $F $SH POST /api/shares/$L5_ID/revoke)" "200"
ok "a guest who is looking at it is cut off at once (410)" "$(gcode $G5 GET /api/share/$L5_TOKEN/study)" "410"
ok "...also the viewer's data" "$(gcode $G5 GET "$D/studies/$UID_/metadata")" "410"
ok "status: unavailable" "$(curl -s $G/api/share/$L5_TOKEN/status | py "d['state']")" "unavailable"
ok "unlocking: 410" "$(unlock_code $L5_TOKEN $L5_PW -H 'CF-Connecting-IP: 10.4.0.1')" "410"
ok "an administrator can revoke someone else's link" "$(code $F $A POST /api/shares/$L6_ID/revoke)" "200"
ok "...and that guest is cut off" "$(gcode $G6 GET /api/share/$L6_TOKEN/study)" "410"
ok "the staff list shows both as revoked" "$(body $F $SH /api/shares | py "sorted(s['status'] for s in d if s['id'] in ($L5_ID,$L6_ID))")" "['revoked', 'revoked']"
has "the audit log records the revocations" "$(body $F $A '/api/admin/audit?limit=300')" "share_revoked"
ok "the other links were not touched" "$(gcode $GC GET /api/share/$L1_TOKEN/study)" "200"

echo "== a link can be limited by the administrator"
put $A '{"share_max_hours":24,"share_default_hours":12,"share_max_downloads":2,"share_default_downloads":2}' > /dev/null
ok "the new maximums are applied at once (48 h now refused)" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"hours":48}')" "400"
ok "...3 downloads refused" "$(code $F $SH POST /api/studies/$SID/share -H "$J" -d '{"downloads":3}')" "400"
ok "...and the new defaults are used" "$(mkshare $SH '{}' | py "str(d['hours'])+'/'+str(d['max_downloads'])")" "12/2"
ok "the UI is told the new limits" "$(body $F $SH /api/me | py "str(d['features']['share']['max_hours'])+'/'+str(d['features']['share']['default_downloads'])")" "24/2"
put $A '{"share_max_hours":720,"share_default_hours":48,"share_max_downloads":20,"share_default_downloads":1}' > /dev/null

echo "== search, modality filter, series"
body $F $V "/api/studies?modality=ct,rx&patient_name=DOE" > /dev/null; Q=$(tail -1 find.log)
has "modalities become a DICOM 'any of' list CT\\CR\\DX" "$Q" '"ModalitiesInStudy": "CT\\\\CR\\\\DX"'
has "newest first (OrderBy) and computed tags" "$Q" '"OrderBy"'
ok "invalid modality -> 400" "$(code $F $V GET '/api/studies?modality=C%3BT')" "400"
body $F $V "/api/series?modality=US,mr" > /dev/null
has "series search uses Modality list" "$(tail -2 find.log | head -1)" '"Modality": "US\\\\MR"'
ok "study result carries its modalities" "$(body $F $V '/api/studies' | py "','.join(d['items'][0]['modalities'])")" "CT,SR"
ok "series of a study sorted, 2 series" "$(body $F $V /api/studies/$SID/series | py "len(d)")" "2"
ok "read-only user can search" "$(code $F $RD GET /api/studies)" "200"

echo "== thumbnails"
curl -s -D th.h -o th.b -H "Cookie: portal_session=$V" "$F/api/studies/$SID/thumbnail"
has "study thumbnail is a JPEG, never stored by browsers" "$(cat th.h)" "image/jpeg"
has "...no-store" "$(cat th.h)" "private, no-store"
ok "picks the CT series (not the bigger report), middle image fails -> falls back (a2 then a1)" "$(python3 -c "import json;print(','.join(json.loads(l)['id'] for l in open('rendered.log')))")" "a2,a1"
N=$(wc -l < rendered.log); body $F $V /api/studies/$SID/thumbnail -o /dev/null
ok "second request is served from the cache" "$(wc -l < rendered.log)" "$N"
ok "report series has no preview -> 404" "$(code $F $V GET /api/series/$SR/thumbnail)" "404"
ok "needs visualize: read-only user -> 403" "$(code $F $RD GET /api/studies/$SID/thumbnail)" "403"
ok "invalid id -> 400" "$(code $F $V GET '/api/studies/..%2Fsystem/thumbnail')" "400"
put $A '{"thumbnails_enabled":false}' > /dev/null
ok "switched off: 404" "$(code $F $V GET /api/studies/$SID/thumbnail)" "404"
put $A '{"thumbnails_enabled":true}' > /dev/null

echo "== send a study to a DICOM node, follow the transfer"
ok "list nodes (AllowStore=false hidden)" "$(body $F $S /api/modalities | py "','.join(n['id'] for n in d)")" "down,ris"
ok "viewer cannot list nodes (403)" "$(code $F $V GET /api/modalities)" "403"
R1=$(body $F $S /api/studies/$SID/send -X POST -H "$J" -d '{"target":"ris"}')
has "Orthanc job id returned" "$R1" "27d7b341"
has "asynchronous store requested" "$(tail -1 store.log)" '"Synchronous": false'
ok "unknown destination -> 400" "$(code $F $S POST /api/studies/$SID/send -H "$J" -d '{"target":"../tools"}')" "400"
P1=$(body $F $S /api/transfers); T1=$(echo "$P1" | py "d[0]['state']"); T2=$(body $F $S /api/transfers | py "d[0]['state']"); T3=$(body $F $S /api/transfers | py "d[0]['state']")
ok "job state Running, Running, Success" "$T1,$T2,$T3" "Running,Running,Success"
ok "while it runs: progress, images and run time" "$(echo "$P1" | py "(d[0]['progress'], d[0]['instances'], d[0]['failed'], d[0]['runtime'])")" "(40, 120, 0, 1.5)"
N=$(wc -l < jobs.log); for i in 1 2 3; do body $F $S /api/transfers > /dev/null; done
ok "finished transfers are remembered: Orthanc is not asked again" "$(wc -l < jobs.log)" "$N"
ok "...with what they did (images, run time)" "$(body $F $S /api/transfers | py "(d[0]['state'], d[0]['instances'], d[0]['runtime'])")" "('Success', 120, 3.5)"

echo "== upload and download"
ok "upload a file" "$(code $F $A POST /api/upload -H 'Content-Type: application/dicom' --data-binary @small.dcm)" "200"
ok "upload needs the upload permission" "$(code $F $V POST /api/upload --data-binary @small.dcm)" "403"
ok "ZIP download streams" "$(body $F $A /api/studies/$SID/download | wc -c | awk '{print ($1>1000)?"ok":"short"}')" "ok"
ok "download needs the download permission" "$(code $F $V GET /api/studies/$SID/download)" "403"

echo "== branding (title, icon, logo)"
P=$(curl -s $F/api/public)
ok "default: no custom logo, built-in icon" "$(echo $P | py "str(d['logo'])+' '+d['favicon']['url']")" "None /favicon.svg"
put $A '{"browser_title":"A&B <b>x</b>"}' > /dev/null
has "window title is written into the HTML, escaped" "$(curl -s $F/)" '<title>A&amp;B &lt;b&gt;x&lt;/b&gt;</title>'
put $A '{"browser_title":"","portal_name":"Sunrise Radiology"}' > /dev/null
has "empty window title falls back to the portal name" "$(curl -s $F/)" "<title>Sunrise Radiology</title>"
up() { curl -s -o up.out -w "%{http_code}" -X PUT -H "Cookie: portal_session=$1" -H "$H" -H "Content-Type: ${4:-application/octet-stream}" --data-binary @$3 $F/api/admin/branding/$2; }
ok "upload a PNG logo" "$(up $A logo logo.png image/png)" "200"
ok "the logo is public and served as PNG" "$(curl -s -o /dev/null -w '%{content_type}' $F/branding/logo)" "image/png"
has "uploaded images are sandboxed" "$(curl -sI $F/branding/logo)" "sandbox"
ok "upload a website icon" "$(up $A favicon icon.png image/png)" "200"
has "the HTML links the custom icon" "$(curl -s $F/)" 'href="/branding/favicon?v='
ok "SVG with <script> refused" "$(up $A logo evil_script.svg image/svg+xml)" "400"
ok "SVG with onload= refused" "$(up $A logo evil_onload.svg image/svg+xml)" "400"
ok "text file refused" "$(up $A logo notes.txt image/png)" "400"
ok "viewers cannot change the branding" "$(up $V logo logo.png)" "403"
ok "the internet listener shows the same logo" "$(curl -s $G/api/public | py "d['logo']['custom']")" "True"
has "the invitation page carries the configured window title" "$(curl -s $G/s/$L1_TOKEN)" "<title>Sunrise Radiology</title>"
has "...and the custom icon" "$(curl -s $G/s/$L1_TOKEN)" 'href="/branding/favicon?v='

echo "== settings: live application, validation, secrets"
DOC=$(body $F $A /api/admin/settings)
ok "Orthanc password is set but never sent" "$(echo $DOC | py "d['settings']['orthanc_password_set']")" "True"
hasnt "the password value is nowhere in the answer" "$DOC" "s3cr3tpw"
ok "session_hours 0 -> 400" "$(put $A '{"session_hours":0}' | tail -1)" "400"
ok "unknown setting -> 400" "$(put $A '{"nope":1}' | tail -1)" "400"
ok "non-admin cannot read settings (403)" "$(code $F $V GET /api/admin/settings)" "403"
put $A '{"session_hours":1}' > /dev/null
has "new session length used by the next login" "$(curl -s -D - -o /dev/null -H "$H" -H "$J" -d '{"username":"admin","password":"SuperSecret123"}' $F/api/login)" "Max-Age=3600"
put $A '{"session_hours":12,"max_upload_mb":1}' > /dev/null
ok "upload limit is live: 2 MB refused" "$(code $F $A POST /api/upload -H 'Content-Type: application/dicom' --data-binary @big.dcm)" "413"
put $A '{"max_upload_mb":2048}' > /dev/null
ok "another Orthanc address needs its password typed again (400)" "$(put $A '{"orthanc_url":"http://127.0.0.1:1"}' | tail -1)" "400"
put $A '{"orthanc_url":"http://127.0.0.1:1","orthanc_password":"s3cr3tpw"}' > /dev/null
ok "a wrong Orthanc address takes effect at once (502)" "$(code $F $V GET /api/studies)" "502"
put $A '{"orthanc_url":"http://127.0.0.1:18042","orthanc_password":"s3cr3tpw"}' > /dev/null
ok "...and the right one restores service" "$(code $F $V GET /api/studies)" "200"
T=$(body $F $A /api/admin/orthanc/test -X POST -H "$J" -d '{}')
ok "Test connection reports version and plugins" "$(echo $T | py "str(d['ok'])+' '+d['version']+' ohif='+str(d['ohif'])")" "True 1.12.10 ohif=True"
OUT=$(put $A '{"bind_addr":"127.0.0.1:18090"}')
has "the intranet listener moves at runtime" "$OUT" "now listens on 127.0.0.1:18090"
ok "new port answers, old one is closed" "$(curl -s -o /dev/null -w '%{http_code}' $F/healthz --max-time 2 | sed 's/200/old-open/')/$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18090/healthz)" "000/200"
F=http://127.0.0.1:18090
put $A '{"bind_addr":"127.0.0.1:18080"}' > /dev/null; F=http://127.0.0.1:18080

echo "== sign-in hardening"
lc() { curl -s -o /dev/null -w "%{http_code}" -H "$H" -H "$J" -d "{\"username\":\"$1\",\"password\":\"$2\"}" "${@:3}" $F/api/login; }
ok "70-character user name -> 400" "$(lc "$(python3 -c 'print("x"*70)')" whatever12345)" "400"
ok "user name with a colon -> 400" "$(lc 'ip:1.2.3.4' whatever12345)" "400"
ok "password over 1024 characters -> 400" "$(lc admin "$(python3 -c 'print("p"*1100)')")" "400"
hasnt "none of that reached the audit log" "$(body $F $A '/api/admin/audit?limit=300')" "xxxxxxxxxx"
# (other client addresses are simulated with other loopback source addresses: 127.0.0.x)
for i in $(seq 1 20); do lc "user$i" wrong$i --interface 127.0.0.7 > /dev/null; done
ok "an address that fails 20 times with 20 names is locked (429)" "$(lc admin SuperSecret123 --interface 127.0.0.7)" "429"
ok "another address is not affected" "$(lc admin SuperSecret123 --interface 127.0.0.8)" "200"
for i in 1 2 3 4 5; do lc victim wrong$i --interface 127.0.0.$((20+i)) > /dev/null; done
ok "an account is locked after 5 failures from different addresses" "$(lc victim wrong6 --interface 127.0.0.29)" "429"
FIRST=""; THIRD=""; LAST=""
for i in $(seq 1 22); do C=$(login $F capuser CapUserPass123); [ $i -eq 1 ] && FIRST=$C; [ $i -eq 3 ] && THIRD=$C; LAST=$C; done
ok "sessions per user are capped: the oldest is dropped" "$(code $F $FIRST GET /api/me)/$(code $F $THIRD GET /api/me)/$(code $F $LAST GET /api/me)" "401/200/200"
ok "Weasis links reuse the user's token" "$(tok $V)" "$(tok $V)"
curl -s -D js.h -o /dev/null $F/static/app.js; E=$(grep -i '^etag' js.h | sed 's/[^"]*\("[^"]*"\).*/\1/')
ok "static files: matching ETag -> 304" "$(curl -s -o /dev/null -w '%{http_code}' -H "If-None-Match: $E" $F/static/app.js)" "304"
has "Permissions-Policy header" "$(curl -sI $F/)" "permissions-policy"
has "the page may show the thumbnails it loads (CSP img-src allows blob:)" "$(curl -sI $F/ | grep -i content-security-policy)" "img-src 'self' data: blob:"
has "API answers are no-store" "$(curl -sI -H "Cookie: portal_session=$A" $F/api/me)" "cache-control: no-store"
has "HSTS only over HTTPS" "$(curl -sI -H 'X-Forwarded-Proto: https' $F/)" "strict-transport-security"
if on_windows; then skip "database file is private (600)" "Unix file permissions do not exist on Windows; the portal sets them on Linux and macOS"
else ok "database file is private (600)" "$(stat -c %a $WORK/portal.db)" "600"; fi

echo "== Orthanc with and without an account"
# Orthanc may be protected by users (HTTP Basic) or have NO users and only accept a list of allowed
# clients / IPs. The portal must work with both, tell the administrator which one it is using, and
# explain a refusal in the words that fit that setup. The fake Orthanc switches between the setups.
otest() { body $F $A /api/admin/orthanc/test -X POST -H "$J" -d "${1:-{\}}"; }
sview() { body $F $A /api/admin/settings | py "$1"; }
# What the fake Orthanc received since the last mark_auth: any request? how many with an Authorization
# header? how many with Basic credentials? (The log is never emptied: on Windows a write still in
# progress could then land past the new end of the file. Counting lines from a mark avoids that race.)
mark_auth() { AUTH_FROM=$(wc -l < "$WORK/auth.log"); }
sent()  { python3 -c "import json,sys;L=[json.loads(l) for l in open(sys.argv[1]).readlines()[int(sys.argv[2]):] if l.strip()];print(len(L)>0, sum(1 for r in L if r['authorization']), sum(1 for r in L if (r['authorization'] or '').startswith('Basic ')))" "$WORK/auth.log" "${AUTH_FROM:-0}"; }

T=$(otest)
has "with an account: the test says which one it used" "$(echo "$T" | py "d['message']")" "with the account 'orthanc'"
ok "...and reports it" "$(echo "$T" | py "d['account']")" "orthanc"
ok "the saved account has a password" "$(sview "d['settings']['orthanc_password_set']")" "True"

# --- the portal is switched to "no account" while Orthanc still wants one
ok "switching to 'no account' is accepted" "$(put $A '{"orthanc_username":"","clear_orthanc_password":true}' | tail -1)" "200"
ok "...the user name is empty" "$(sview "repr(d['settings']['orthanc_username'])")" "''"
ok "...and no password is kept" "$(sview "d['settings']['orthanc_password_set']")" "False"
ok "Orthanc wants an account and the portal has none: 502" "$(code $F $V GET /api/studies)" "502"
has "...the message says the portal connects without an account" "$(body $F $V /api/studies)" "set to connect without an account"
T=$(otest)
ok "Test connection: refused" "$(echo "$T" | py "d['ok']")" "False"
has "...and advises entering the account" "$(echo "$T" | py "d['message']")" "Enter the account"

# --- an Orthanc without users, which accepts this machine
mock_auth none; mark_auth
ok "Orthanc without users: the study list works" "$(code $F $V GET /api/studies)" "200"
ok "...a study's series" "$(code $F $V GET /api/studies/$SID/series)" "200"
ok "...a ZIP download" "$(code $F $A GET /api/studies/$SID/download)" "200"
ok "...a thumbnail" "$(code $F $V GET /api/studies/$SID/thumbnail)" "200"
ok "...the viewer proxy (DICOMweb)" "$(code $F $V GET /dicom-web/studies)" "200"
ok "...sending to a DICOM node" "$(code $F $S POST /api/studies/$SID/send -H "$J" -d '{"target":"ris"}')" "200"
ok "no Authorization header is ever sent without an account" "$(sent)" "True 0 0"
T=$(otest)
ok "Test connection works without an account" "$(echo "$T" | py "str(d['ok'])+' '+str(d['account'])")" "True None"
has "...and says so" "$(echo "$T" | py "d['message']")" "without an account"

# --- an Orthanc without users that does NOT accept this machine
mock_auth deny
ok "machine not on Orthanc's allowed list: 502" "$(code $F $V GET /api/studies)" "502"
has "...the message points at the allowed list" "$(body $F $V /api/studies)" "allowed"
has "...and at the address used from Docker" "$(body $F $V /api/studies)" "Docker"
ok "...the viewer proxy refuses too (502)" "$(code $F $V GET /dicom-web/studies)" "502"
T=$(otest)
has "Test connection: Orthanc refuses this machine" "$(echo "$T" | py "d['message']")" "refuses this machine"
ok "...not ok" "$(echo "$T" | py "d['ok']")" "False"

# --- an account is configured: credentials are sent, whatever Orthanc does with them
put $A '{"orthanc_username":"orthanc","orthanc_password":"s3cr3tpw"}' > /dev/null
T=$(otest)
has "account configured but Orthanc still forbids: the message names the account" "$(echo "$T" | py "d['message']")" "does not allow the account 'orthanc'"
mock_auth basic; mark_auth
ok "Orthanc with users and the right account: works" "$(code $F $V GET /api/studies)" "200"
ok "...every request carried the account's credentials" "$(sent | awk '{print ($1=="True" && $2==$3 && $2>0) ? "yes" : "no"}')" "yes"
mock_auth none; mark_auth
ok "an account is sent even to an Orthanc that ignores it" "$(code $F $V GET /api/studies)/$(sent | awk '{print ($1=="True" && $2==$3) ? "sent" : "missing"}')" "200/sent"
mock_auth basic
put $A '{"orthanc_password":"wrong-password"}' > /dev/null
T=$(otest)
has "a wrong password is reported as such" "$(echo "$T" | py "d['message']")" "refused the account 'orthanc'"
ok "...the portal then answers 502" "$(code $F $V GET /api/studies)" "502"
put $A '{"orthanc_password":"s3cr3tpw"}' > /dev/null
ok "the right password restores service" "$(code $F $V GET /api/studies)" "200"

# --- the rules of the settings themselves
put $A '{"orthanc_username":""}' > /dev/null
ok "an empty user name forgets the password too (even without asking)" "$(sview "d['settings']['orthanc_password_set']")" "False"
T=$(otest '{"username":"orthanc","password":"s3cr3tpw"}')
ok "Test connection can try an account that is not saved yet" "$(echo "$T" | py "str(d['ok'])+' '+d['account']")" "True orthanc"
ok "...without changing the saved settings" "$(sview "repr(d['settings']['orthanc_username'])")" "''"
put $A '{"orthanc_username":"orthanc","orthanc_password":"s3cr3tpw"}' > /dev/null
ok "the account can be set again" "$(code $F $V GET /api/studies)" "200"

echo "== changing one's own password"
A_OTHER=$(login $F admin SuperSecret123)
ADMIN_ID=$(body $F $A /api/admin/users | py "[u['id'] for u in d['users'] if u['username']=='admin'][0]")
ok "an administrator changes their own password" "$(code $F $A PUT /api/admin/users/$ADMIN_ID -H "$J" -d '{"password":"NewSuperSecret456"}')" "200"
ok "...the session in use keeps working" "$(code $F $A GET /api/me)" "200"
ok "...every other session of that account is signed out" "$(code $F $A_OTHER GET /api/me)" "401"
ok "...and the new password works" "$(login $F admin NewSuperSecret456 | tr -d '\n' | wc -c | tr -d ' ')" "64"
code $F $A PUT /api/admin/users/$ADMIN_ID -H "$J" -d '{"password":"SuperSecret123"}' > /dev/null

echo "== administrators"
mkuser admin2 AdminTwoPass123 '"read","visualize","upload","download","send","admin"'
ID1=$(body $F $A /api/admin/users | py "[u['id'] for u in d['users'] if u['username']=='admin'][0]")
ID2=$(body $F $A /api/admin/users | py "[u['id'] for u in d['users'] if u['username']=='admin2'][0]")
B=$(login $F admin2 AdminTwoPass123)
( curl -s -o /dev/null -w "%{http_code}" -X PUT -H "Cookie: portal_session=$A" -H "$H" -H "$J" -d '{"permissions":["read"]}' $F/api/admin/users/$ID2 > c1.out &
  curl -s -o /dev/null -w "%{http_code}" -X PUT -H "Cookie: portal_session=$B" -H "$H" -H "$J" -d '{"permissions":["read"]}' $F/api/admin/users/$ID1 > c2.out & wait )
ok "two administrators demoting each other: exactly one succeeds" "$(printf '%s\n%s\n' "$(cat c1.out)" "$(cat c2.out)" | grep -c '^200$')" "1"
ok "...and one active administrator always remains" "$(sqlval "select count(*) from users where active=1 and permissions like '%admin%'")" "1"

echo "== first start without an account"
# First start without any account, as the compose file of deploy/existing-orthanc does it
# (it passes ORTHANC_USERNAME and ORTHANC_PASSWORD as EMPTY values, and Orthanc has no users)
export MOCK_AUTH=none
stack_fresh ORTHANC_USERNAME= ORTHANC_PASSWORD=
unset MOCK_AUTH
cd "$WORK"
A=$(login $F admin SuperSecret123)
ok "empty ORTHANC_USERNAME / ORTHANC_PASSWORD start the portal without an account" "$(sview "repr(d['settings']['orthanc_username'])+str(d['settings']['orthanc_password_set'])")" "''False"
ok "...and it works against an Orthanc that has no users" "$(code $F $A GET /api/studies)" "200"
has "...Test connection says it is connected without an account" "$(otest | py "d['message']")" "Connected to Orthanc 1.12.10 without an account"

echo "== ports: busy ports, fallback and LISTENERS_FROM_ENV"
echo "== optional features (Settings > Features)"
S2=bbbbbbbb-cccccccc-dddddddd-eeeeeeee-ffffffff
SERIES_ID=11111111-22222222-33333333-44444444-55555555; SR_ID=99999999-88888888-77777777-66666666-55555555
INST=a1
A=$(login $F admin SuperSecret123)
# Users of this part only (earlier parts change the accounts above).
mkuser fviewer FViewerPass123 '"read","visualize"'
mkuser freader FReaderPass123 '"read"'
mkuser fsender FSenderPass123 '"read","send"'
mkuser fsharer FSharerPass123 '"read","visualize","share"'
V=$(login $F fviewer FViewerPass123); RD=$(login $F freader FReaderPass123)
S=$(login $F fsender FSenderPass123); SH=$(login $F fsharer FSharerPass123)
mkuser deleter DeleterPass123 '"read","delete"'
mkuser editor  EditorPass123 '"read","edit"'
mkuser fetcher FetcherPass123 '"read","retrieve"'
mkuser planner PlannerPass123 '"worklists"'
mkuser getter  GetterPass123 '"read","visualize","download"'
mkuser tagger  TaggerPass123 '"read","tags"'
DL=$(login $F deleter DeleterPass123); ED=$(login $F editor EditorPass123); FE=$(login $F fetcher FetcherPass123)
PL=$(login $F planner PlannerPass123); GT=$(login $F getter GetterPass123); TG=$(login $F tagger TaggerPass123)
feat() { body $F $1 /api/me | py "$2"; }
ok "the risky features are off by default" "$(feat $A "' '.join(str(d['features']['options'][k]) for k in ('delete','modify','anonymize','add_series','retrieve','worklists','raw_api'))")" "False False False False False False False"
ok "...the harmless ones on (bulk, images, one link for several studies, jobs, system)" "$(feat $A "' '.join(str(d['features']['options'][k]) for k in ('bulk','instances','multi_share','jobs_page','system_page','labels'))")" "True True True True True True"
ok "Jobs and System are for administrators only" "$(feat $V "str(d['features']['options']['jobs_page'])+' '+str(d['features']['options']['system_page'])")" "False False"
ok "the new permissions are offered in the users screen" "$(body $F $A /api/admin/users | py "' '.join(p['key'] for p in d['permissions'] if p['key'] in ('delete','edit','retrieve','worklists'))")" "delete edit retrieve worklists"
ok "a permission that needs 'read' is refused without it (400)" "$(code $F $A POST /api/admin/users -H "$J" -d '{"username":"badedit","password":"BadEditPass123","permissions":["edit"]}')" "400"

echo "-- images, tags, PDF, single files"
ok "the images of a series (read)" "$(body $F $RD /api/series/$SERIES_ID/instances | py "','.join(i['id']+':'+i['number'] for i in d)")" "a1:1,a2:2,a3:3"
ok "...each says whether it is a PDF" "$(body $F $RD /api/series/$SERIES_ID/instances | py "str(d[0]['is_pdf'])")" "False"
ok "the DICOM tags of an image need the 'tags' permission (403 for read only)" "$(code $F $RD GET /api/instances/$INST/tags)" "403"
ok "...with it: the tags" "$(body $F $TG /api/instances/$INST/tags | py "d['0010,0010']['Value']")" "DOE^JOHN"
ok "...an administrator too" "$(code $F $A GET /api/instances/$INST/tags)" "200"
ok "the 'tags' permission is offered in the users screen" "$(body $F $A /api/admin/users | py "'tags' in [p['key'] for p in d['permissions']]")" "True"
ok "...it needs 'read' (400)" "$(code $F $A POST /api/admin/users -H "$J" -d '{"username":"badtags","password":"BadTagsPass123","permissions":["tags"]}')" "400"
ok "DICOM details of a study: the tags its images share" "$(body $F $TG /api/studies/$SID/tags | py "d['0010,0020']['Value']+' '+d['0008,1032']['Type']")" "P-001 Sequence"
ok "...not a tag that differs from image to image, nor the pixel data" "$(body $F $TG /api/series/$SERIES_ID/tags | py "str('0020,0013' in d)+' '+str('7fe0,0010' in d)")" "False False"
[ -f "$WORK/shared_tags.log" ] && R=yes || R=no
ok "...a few images are read, not Orthanc's shared-tags (which reads every file)" "$R" "no"
ok "DICOM details of a series" "$(body $F $TG /api/series/$SERIES_ID/tags | py "d['0008,0060']['Value']")" "CT"
ok "...need the 'tags' permission (403 for read only)" "$(code $F $RD GET /api/studies/$SID/tags)/$(code $F $RD GET /api/series/$SERIES_ID/tags)" "403/403"
ok "...an unknown study or series (404)" "$(code $F $TG GET /api/studies/00000000-00000000-00000000-00000000-00000000/tags)/$(code $F $TG GET /api/series/00000000-00000000-00000000-00000000-00000000/tags)" "404/404"
ok "...a bad id is refused (400)" "$(code $F $TG GET '/api/studies/..%2Fsystem/tags')" "400"
has "...looking at them is in the audit log" "$(body $F $A '/api/admin/audit?action=view_tags&limit=5')" "P-001"
ok "an image's picture needs visualize (403 for read only)" "$(code $F $RD GET /api/instances/$INST/preview)" "403"
ok "...with visualize: a JPEG" "$(curl -s -o /dev/null -w '%{content_type}' -H "Cookie: portal_session=$V" $F/api/instances/$INST/preview)" "image/jpeg"
ok "a PDF report opens in the browser (inline)" "$(curl -s -D - -o /dev/null -H "Cookie: portal_session=$V" $F/api/instances/$INST/pdf | grep -i '^content-disposition' | tr -d '\r')" "content-disposition: inline; filename=\"report.pdf\""
ok "one DICOM file needs download (403 for a viewer)" "$(code $F $V GET /api/instances/$INST/download)" "403"
ok "...with download: the file" "$(body $F $GT /api/instances/$INST/download)" "DICM-one-file"
has "...recorded in the audit log" "$(body $F $A '/api/admin/audit?limit=5')" "download_instance"
ok "a bad instance id is refused (400)" "$(code $F $TG GET '/api/instances/..%2Fsystem/tags')" "400"
put $A '{"instance_browser":false,"single_file_download":false}' > /dev/null
ok "switched off: no images list (403)" "$(code $F $RD GET /api/series/$SERIES_ID/instances)" "403"
ok "...no single files (403)" "$(code $F $GT GET /api/instances/$INST/download)" "403"
put $A '{"instance_browser":true,"single_file_download":true}' > /dev/null
ok "NIfTI is off by default (403)" "$(code $F $GT GET /api/series/$SERIES_ID/nifti)" "403"
put $A '{"nifti_export":true}' > /dev/null
ok "...switched on: the .nii.gz of the series" "$(curl -s -D - -o /dev/null -H "Cookie: portal_session=$GT" $F/api/series/$SERIES_ID/nifti | grep -i '^content-disposition' | tr -d '\r')" "content-disposition: attachment; filename=\"series_11111111.nii.gz\""
put $A '{"nifti_export":false}' > /dev/null

echo "-- several studies at once"
ok "several studies in one ZIP" "$(body $F $GT "/api/download?studies=$SID,$S2")" "PK"$'\x03\x04'"several-studies"
ok "...through Orthanc's create-archive with both" "$(tail -1 "$WORK/archive.log" | py "d['tool']+' '+','.join(d['body']['Resources'])")" "/tools/create-archive $SID,$S2"
ok "...or with a DICOMDIR (create-media)" "$(body $F $GT "/api/download?studies=$SID&dicomdir=true" > /dev/null; tail -1 "$WORK/archive.log" | py "d['tool']")" "/tools/create-media"
ok "...needs download (403)" "$(code $F $V GET "/api/download?studies=$SID")" "403"
ok "...ids are checked (400)" "$(code $F $GT GET "/api/download?studies=$SID,../x")" "400"
ok "send several studies: one transfer each" "$(body $F $S /api/send -X POST -H "$J" -d "{\"target\":\"ris\",\"studies\":[\"$SID\",\"$S2\"]}" | py "str(d['started'])+' '+str(len(d['errors']))")" "2 0"
put $A '{"bulk_actions":false}' > /dev/null
ok "bulk actions switched off: no ZIP of several (403)" "$(code $F $GT GET "/api/download?studies=$SID,$S2")" "403"
ok "...no sending several (403)" "$(code $F $S POST /api/send -H "$J" -d "{\"target\":\"ris\",\"studies\":[\"$SID\"]}")" "403"
put $A '{"bulk_actions":true}' > /dev/null

echo "-- one link for several studies"
put $A '{"share_public_url":"https://pacs.example.com"}' > /dev/null
MS=$(body $F $SH /api/shares -X POST -H "$J" -d "{\"studies\":[\"$SID\",\"$S2\"],\"minutes\":60,\"downloads\":2}")
MS_TOKEN=$(echo "$MS" | py "d['url'].rsplit('/s/',1)[1]"); MS_PW=$(echo "$MS" | py "d['password']")
has "one link for two studies: its label says so" "$(echo "$MS" | py "d['label']")" "+ 1 more"
ok "...the Shares list counts its studies" "$(body $F $SH /api/shares | py "[s['study_count'] for s in d if s['id']==$(echo "$MS" | py "d['id']")][0]")" "2"
MC=$(unlock $MS_TOKEN "$MS_PW")
ok "...the guest sees both studies" "$(gbody $MC /api/share/$MS_TOKEN/study | py "' / '.join(s['study']['description'] for s in d['studies'])")" "CT CHEST <script>alert(1)</script> / MR KNEE"
ok "...the viewer opens both" "$(gbody $MC /api/share/$MS_TOKEN/study | py "d['viewer']['url']")" "/ohif/viewer?StudyInstanceUIDs=1.2.826.0.1.3680043.8.498.1,1.2.826.0.1.3680043.8.498.2"
ok "...the viewer may read the second study" "$(gcode $MC GET /dicom-web/studies/1.2.826.0.1.3680043.8.498.2/metadata)" "200"
ok "...but no other study (403)" "$(gcode $MC GET /dicom-web/studies/1.2.826.0.1.3680043.8.498.9/metadata)" "403"
ok "...downloading the second study uses one download" "$(gcode $MC GET "/api/share/$MS_TOKEN/download?study=1")/$(gbody $MC /api/share/$MS_TOKEN/study | py "d['downloads']['left']")" "200/1"
ok "...a study that is not in the link: 404" "$(gcode $MC GET "/api/share/$MS_TOKEN/download?study=5")" "404"
put $A '{"multi_study_shares":false}' > /dev/null
ok "switched off: no link for several studies (403)" "$(code $F $SH POST /api/shares -H "$J" -d "{\"studies\":[\"$SID\",\"$S2\"]}")" "403"
ok "...one study through the same route still works" "$(code $F $SH POST /api/shares -H "$J" -d "{\"studies\":[\"$SID\"]}")" "200"
put $A '{"multi_study_shares":true}' > /dev/null

echo "-- delete, modify, anonymize, add a series"
ok "deleting is off by default, even for an administrator (403)" "$(code $F $A DELETE /api/studies/$S2)" "403"
put $A '{"allow_delete":true,"allow_modify":true,"allow_anonymize":true,"allow_add_series":true}' > /dev/null
ok "switched on: still needs the delete permission (403 for a reader)" "$(code $F $RD DELETE /api/studies/$S2)" "403"
ok "...with it: deleted" "$(code $F $DL DELETE /api/studies/$S2)" "200"
ok "...Orthanc was asked to delete it" "$(tail -1 "$WORK/delete.log" | py "d['kind']+' '+d['id']")" "studies $S2"
has "...and the audit log says what" "$(body $F $A '/api/admin/audit?limit=5')" "delete_studies"
ok "a series and an image can be deleted too" "$(code $F $DL DELETE /api/series/$SR_ID)/$(code $F $DL DELETE /api/instances/a2)" "200/200"
ok "modifying needs edit (403 for the deleter)" "$(code $F $DL POST /api/studies/$SID/modify -H "$J" -d '{"replace":{"PatientName":"DOE^JANE"}}')" "403"
MJ=$(body $F $ED /api/studies/$SID/modify -X POST -H "$J" -d '{"replace":{"PatientName":"DOE^JANE","StudyDate":"20240518"},"keep_uids":true}')
ok "...with edit: a job" "$(echo "$MJ" | py "str(len(d['job_id']) > 10)")" "True"
ok "...Orthanc got the new values, kept the UIDs, replaced the original" "$(tail -1 "$WORK/modify.log" | py "d['body']['Replace']['PatientName']+' '+','.join(d['body']['Keep'])+' '+str(d['body']['KeepSource'])")" "DOE^JANE StudyInstanceUID,SeriesInstanceUID,SOPInstanceUID False"
ok "...the job can be followed" "$(body $F $ED /api/jobs/$(echo "$MJ" | py "d['job_id']") | py "d['state']")" "Success"
ok "only listed tags can be changed (400)" "$(code $F $ED POST /api/studies/$SID/modify -H "$J" -d '{"replace":{"SOPInstanceUID":"1.2"}}')" "400"
ok "...with valid values (a date is YYYYMMDD: 400)" "$(code $F $ED POST /api/studies/$SID/modify -H "$J" -d '{"replace":{"StudyDate":"2024-05-18"}}')" "400"
ok "moving a study to another patient copies that patient" "$(body $F $ED /api/studies/$SID/move -X POST -H "$J" -d "{\"patient_from_study\":\"$S2\"}" > /dev/null; tail -1 "$WORK/modify.log" | py "d['body']['Replace']['PatientID']")" "P-001"
ok "moving a series to a new study gives it a new StudyInstanceUID" "$(body $F $ED /api/series/$SERIES_ID/move -X POST -H "$J" -d '{"study":"new","description":"Split"}' > /dev/null; tail -1 "$WORK/modify.log" | py "d['body']['Replace']['StudyInstanceUID'][:5]+' '+d['body']['Replace']['StudyDescription']")" "2.25. Split"
ok "anonymizing keeps the original by default" "$(body $F $ED /api/studies/$SID/anonymize -X POST -H "$J" -d '{"patient_id":"ANON-1"}' > /dev/null; tail -1 "$WORK/modify.log" | py "d['action']+' '+d['body']['Replace']['PatientID']+' '+str(d['body']['KeepSource'])")" "anonymize ANON-1 True"
ok "adding a series of PDF files" "$(body $F $ED /api/studies/$SID/add-series -X POST -H "$J" -d '{"description":"Report","files":["data:application/pdf;base64,JVBERi0xLjQK"]}' | py "d['created']")" "1"
ok "...created as a DOC series of the study" "$(tail -1 "$WORK/create_dicom.log" | py "d['parent']+' '+d['tags']['Modality']")" "$SID DOC"
ok "...only PDF, PNG and JPEG (400)" "$(code $F $ED POST /api/studies/$SID/add-series -H "$J" -d '{"files":["data:text/html;base64,PGgxPg=="]}')" "400"
ok "...needs edit (403)" "$(code $F $RD POST /api/studies/$SID/add-series -H "$J" -d '{"files":["data:application/pdf;base64,JVBERi0xLjQK"]}')" "403"
echo "-- the recycle bin and the retention rule"
BIN=$(body $F $A /api/admin/recycle)
ok "a deleted study and series are kept in the recycle bin" "$(echo "$BIN" | py "sorted((e['level'], e['orthanc_id']) for e in d['entries'])")" "[('series', '$SR_ID'), ('study', '$S2')]"
ok "...with the patient, its size and when it leaves" "$(echo "$BIN" | py "[(e['patient_id'], e['size'] > 0, e['expires_at'] - e['deleted_at']) for e in d['entries'] if e['level'] == 'study']")" "[('P-001', True, 2592000)]"
ok "...a single image is deleted for good" "$(echo "$BIN" | py "any(e['orthanc_id'] == 'a2' for e in d['entries'])")" "False"
has "...the audit log says it is kept" "$(body $F $A '/api/admin/audit?action=delete_studies&limit=1')" "kept in the recycle bin"
ok "only administrators see the bin (403)" "$(code $F $DL GET /api/admin/recycle)" "403"
BS=$(echo "$BIN" | py "[e['id'] for e in d['entries'] if e['level'] == 'study'][0]")
BR=$(echo "$BIN" | py "[e['id'] for e in d['entries'] if e['level'] == 'series'][0]")
ok "a study is restored" "$(code $F $A POST /api/admin/recycle/$BS/restore)" "200"
ok "...Orthanc received the whole ZIP back" "$(tail -1 "$WORK/upload.log" | py "d['len']")" "20000"
ok "...and it left the bin" "$(body $F $A /api/admin/recycle | py "[e['level'] for e in d['entries']]")" "['series']"
has "...in the audit log, with the patient" "$(body $F $A '/api/admin/audit?action=recycle_restored&limit=1')" "P-001"
ok "restoring it twice: 404" "$(code $F $A POST /api/admin/recycle/$BS/restore)" "404"
ok "a series is deleted for good from the bin" "$(code $F $A DELETE /api/admin/recycle/$BR)/$(body $F $A /api/admin/recycle | py "len(d['entries'])")" "200/0"
put $A '{"recycle_bin_days":0}' > /dev/null
ok "bin switched off: deleting is final" "$(body $F $DL /api/studies/$S2 -X DELETE | py "d['recycle_bin']")/$(body $F $A /api/admin/recycle | py "len(d['entries'])")" "None/0"
put $A '{"recycle_bin_days":30}' > /dev/null
ok "the label that spares studies must be a label (400)" "$(put $A '{"retention_keep_label":"with space"}' | tail -1)" "400"
ok "retention is off by default" "$(body $F $A /api/admin/retention | py "d['enabled']")/$(code $F $A POST /api/admin/retention/run)" "False/400"
put $A '{"retention_years":1,"labels_enabled":true,"available_labels":[]}' > /dev/null
ok "retention: what it would delete, before it does" "$(body $F $A /api/admin/retention | py "(d['years'], d['keep_label'], d['servers'][0]['count'], len(d['examples']) if 'examples' in d else len(d['servers'][0]['examples']))")" "(1, 'keep', 1, 1)"
ok "...asked to Orthanc: dated before the cut-off (never an empty date), without the keep label" "$(grep '"StudyDate": "18000101-' $WORK/find.log | tail -1 | py "(d['Query']['StudyDate'][:9], d['Labels'], d['LabelsConstraint'])")" "('18000101-', ['keep'], 'None')"
body $F $A /api/studies/$SID/labels/keep -X PUT > /dev/null
ok "...a study with the keep label is spared" "$(body $F $A /api/admin/retention | py "d['servers'][0]['count']")" "0"
body $F $A /api/studies/$SID/labels/keep -X DELETE > /dev/null
ok "applied now: the expired study goes to the bin" "$(body $F $A /api/admin/retention/run -X POST | py "d['deleted']")/$(body $F $A /api/admin/recycle | py "[e['reason'] for e in d['entries']]")" "1/['retention']"
has "...written in the audit log with the patient" "$(body $F $A '/api/admin/audit?action=retention_deleted&limit=1')" "P-001"
put $A '{"retention_years":0}' > /dev/null
for id in $(body $F $A /api/admin/recycle | py "' '.join(str(e['id']) for e in d['entries'])"); do body $F $A /api/admin/recycle/$id -X DELETE > /dev/null; done

put $A '{"allow_delete":false,"allow_modify":false,"allow_anonymize":false,"allow_add_series":false}' > /dev/null
ok "switched off again: nothing of it works (403 x4)" "$(code $F $DL DELETE /api/series/$SERIES_ID) $(code $F $ED POST /api/studies/$SID/modify -H "$J" -d '{"replace":{"PatientName":"X"}}') $(code $F $ED POST /api/studies/$SID/anonymize -H "$J" -d '{}') $(code $F $ED POST /api/studies/$SID/add-series -H "$J" -d '{"files":[]}')" "403 403 403 403"

echo "-- sending to peers and DICOMweb servers"
ok "only DICOM nodes by default" "$(body $F $S /api/modalities | py "','.join(sorted(set(n['kind'] for n in d)))")" "dicom"
put $A '{"send_to_peers":true,"send_to_dicomweb":true}' > /dev/null
ok "switched on: the peers and DICOMweb servers of Orthanc too" "$(body $F $S /api/modalities | py "','.join(n['id'] for n in d if n['kind']!='dicom')")" "peer:branch,dicomweb:cloud"
ok "...with their address, never their account" "$(body $F $S /api/modalities | py "[n['url'] for n in d if n['id']=='peer:branch'][0]+' '+str('secret-user' in json.dumps(d))")" "https://branch.example.com/orthanc/ False"
ok "send to a peer: Orthanc's peer store" "$(body $F $S /api/studies/$SID/send -X POST -H "$J" -d '{"target":"peer:branch"}' > /dev/null; tail -1 "$WORK/store.log" | py "d.get('peer','')+' '+str(d['Synchronous'])")" "branch False"
ok "send to a DICOMweb server: STOW-RS" "$(body $F $S /api/studies/$SID/send -X POST -H "$J" -d '{"target":"dicomweb:cloud"}' > /dev/null; tail -1 "$WORK/dicomweb_client.log" | py "d['server']+' '+d['action']")" "cloud stow"
ok "...both show in Transfers" "$(body $F $S /api/transfers | py "','.join(t['target'] for t in d[:2])")" "dicomweb:cloud,peer:branch"
ok "send ONE series to a DICOM node: a job" "$(body $F $S /api/series/$SER/send -X POST -H "$J" -d '{"target":"ris"}' | py "len(d['job_id']) > 5")" "True"
ok "...Orthanc is given that series only, as a background job" "$(tail -1 "$WORK/store.log" | py "(d['Resources'], d['Synchronous'])")" "(['$SER'], False)"
has "...in the Transfers list, named with its study and its series" "$(body $F $S /api/transfers | py "d[0]['label']")" " > CT"
ok "...to a peer as well" "$(body $F $S /api/series/$SER/send -X POST -H "$J" -d '{"target":"peer:branch"}' > /dev/null; tail -1 "$WORK/store.log" | py "(d.get('peer'), d['Resources'])")" "('branch', ['$SER'])"
has "...recorded in the audit log with the patient" "$(body $F $A '/api/admin/audit?action=send_series&limit=1')" "P-001"
ok "...needs the send permission (403)" "$(code $F $V POST /api/series/$SER/send -H "$J" -d '{"target":"ris"}')" "403"
ok "...an unknown destination or series (400 / 404)" "$(code $F $S POST /api/series/$SER/send -H "$J" -d '{"target":"../tools"}')/$(code $F $S POST /api/series/ffffffff-ffffffff-ffffffff-ffffffff-ffffffff/send -H "$J" -d '{"target":"ris"}')" "400/404"
put $A '{"send_to_peers":false,"send_to_dicomweb":false}' > /dev/null
ok "switched off: a peer is an unknown destination (400)" "$(code $F $S POST /api/studies/$SID/send -H "$J" -d '{"target":"peer:branch"}')" "400"

echo "-- query / retrieve"
ok "off by default (403)" "$(code $F $FE GET /api/retrieve/sources)" "403"
put $A '{"query_retrieve":true}' > /dev/null
ok "the systems that can be searched (C-FIND nodes and DICOMweb servers)" "$(body $F $FE /api/retrieve/sources | py "','.join(n['id'] for n in d)")" "archive-only,down,ris,dicomweb:cloud"
ok "needs the retrieve permission (403 for a reader)" "$(code $F $RD GET /api/retrieve/sources)" "403"
Q=$(body $F $FE /api/retrieve/query -X POST -H "$J" -d '{"source":"ris","patient_name":"DOE"}')
ok "a search on a DICOM node" "$(echo "$Q" | py "','.join(a['patient_id'] for a in d['answers'])")" "R-1,P-001"
ok "...the name is searched as 'contains'" "$(tail -1 "$WORK/qr.log" | py "d['action']+' '+d['body']['Query']['PatientName']")" "query *DOE*"
ok "...studies already here say so" "$(echo "$Q" | py "','.join(str(bool(a['local_id'])) for a in d['answers'])")" "False,True"
ok "a search needs something to look for (400)" "$(code $F $FE POST /api/retrieve/query -H "$J" -d '{"source":"ris"}')" "400"
ok "a search on a DICOMweb server" "$(body $F $FE /api/retrieve/query -X POST -H "$J" -d '{"source":"dicomweb:cloud","patient_id":"R-1"}' | py "d['answers'][0]['patient_name']")" "REMOTE^ROSA"
ok "retrieving: C-MOVE of that study" "$(body $F $FE /api/retrieve/retrieve -X POST -H "$J" -d '{"source":"ris","study_uid":"1.2.999.900","label":"REMOTE ROSA | 20261001 | CT"}' > /dev/null; tail -1 "$WORK/qr.log" | py "d['action']+' '+d['body']['Resources'][0]['StudyInstanceUID']")" "move 1.2.999.900"
ok "...it shows in the Transfers of that person, as a retrieval" "$(body $F $FE /api/transfers | py "d[0]['direction']+' '+d[0]['study_uid']+' '+d[0]['state']")" "retrieve 1.2.999.900 Success"
ok "...a bad UID is refused (400)" "$(code $F $FE POST /api/retrieve/retrieve -H "$J" -d '{"source":"ris","study_uid":"1.2.x"}')" "400"
put $A '{"query_retrieve":false}' > /dev/null

echo "-- worklists"
ok "off by default (403)" "$(code $F $PL GET /api/worklists)" "403"
put $A '{"worklists_enabled":true}' > /dev/null
WL=$(body $F $PL /api/worklists -X POST -H "$J" -d '{"patient_name":"DOE^JANE","patient_id":"P-9","modality":"us","date":"20261120","time":"0930","description":"Abdomen"}')
ok "a worklist is created through the plugin" "$(tail -1 "$WORK/worklists.log" | py "d['create']['PatientID']+' '+d['create']['ScheduledProcedureStepSequence'][0]['Modality']")" "P-9 US"
ok "...and listed" "$(body $F $PL /api/worklists | py "d[0]['patient_id']+' '+d[0]['modality']+' '+d[0]['time']")" "P-9 US 0930"
WID=$(echo "$WL" | py "d['id']")
ok "changing it: a new one replaces it" "$(body $F $PL /api/worklists/$WID -X PUT -H "$J" -d '{"patient_name":"DOE^JANE","patient_id":"P-9","modality":"CT","date":"20261121"}' > /dev/null; body $F $PL /api/worklists | py "str(len(d))+' '+d[0]['modality']")" "1 CT"
ok "bad values are refused before anything is deleted (400)" "$(code $F $PL PUT /api/worklists/$(body $F $PL /api/worklists | py "d[0]['id']") -H "$J" -d '{"patient_name":"X","patient_id":"P","modality":"CT","date":"2026-11-21"}')/$(body $F $PL /api/worklists | py "len(d)")" "400/1"
ok "deleting it" "$(code $F $PL DELETE /api/worklists/$(body $F $PL /api/worklists | py "d[0]['id']"))/$(body $F $PL /api/worklists | py "len(d)")" "200/0"
ok "needs the worklists permission (403)" "$(code $F $RD GET /api/worklists)" "403"
put $A '{"worklists_enabled":false}' > /dev/null

echo "-- Audit: who accessed which patient's images"
VU=$(body $F $V /api/me | py "d['username']")   # the viewer signed in at this point of the script
views() { body $F $A "/api/admin/audit?user=$VU&action=$1&limit=1000" | py "len(d['entries'])"; }
body $F $V "/api/studies/$SID/series" > /dev/null
ok "opening a study is recorded with its patient and study" "$(body $F $A "/api/admin/audit?user=$VU&action=view_study&limit=1" | py "[(e['patient'], e['study']) for e in d['entries']]")" "[('P-001', '$UID_')]"
N1=$(views view_study); body $F $V "/api/studies/$SID/series" > /dev/null
ok "...once in a while (opening it again at once adds nothing)" "$(views view_study)" "$N1"
body $F $V "/dicom-web/studies/$UID_/series" > /dev/null
for i in 1 2 3 4 5 6 7 8 9 10; do [ "$(views view_images)" != "0" ] && break; sleep 0.3; done
ok "images read through the viewers' DICOMweb proxy are recorded (with the patient found from the UID)" "$(body $F $A "/api/admin/audit?user=$VU&action=view_images&limit=1" | py "[(e['patient'], e['study']) for e in d['entries']]")" "[('P-001', '$UID_')]"
ok "searching by patient gives only that patient's entries" "$(body $F $A '/api/admin/audit?patient=P-001&limit=1000' | py "(len(d['entries']) > 0, {e['patient'] for e in d['entries']})")" "(True, {'P-001'})"
ok "...and the actions there are, for the filter" "$(body $F $A '/api/admin/audit?limit=1' | py "'view_study' in d['actions'] and 'login' in d['actions']")" "True"
ok "...dates: nothing in 2000" "$(body $F $A '/api/admin/audit?from=2000-01-01&to=2000-01-02' | py "len(d['entries'])")" "0"
ok "...a malformed date is refused (400)" "$(code $F $A GET '/api/admin/audit?from=yesterday')" "400"
ok "...pages: the next one starts after the last entry" "$(body $F $A '/api/admin/audit?limit=2' | py "d['next_before'] == d['entries'][-1]['id']")" "True"
CSV=$(body $F $A '/api/admin/audit/export?patient=P-001')
ok "export as CSV, with the same filters" "$(echo "$CSV" | head -1 | tr -d '\r')/$(echo "$CSV" | grep -c 'view_study')" "id,time (UTC),user,action,patient ID,study UID,details/$(views view_study)"
has "...the export itself is in the audit log" "$(body $F $A '/api/admin/audit?action=audit_exported&limit=1')" "patient=P-001"
ok "...administrators only (403)" "$(code $F $V GET /api/admin/audit/export)" "403"

echo "-- Studies limited to some labels (per account and role)"
S2=bbbbbbbb-cccccccc-dddddddd-eeeeeeee-ffffffff; UID2=1.2.826.0.1.3680043.8.498.2
put $A '{"labels_enabled":true,"available_labels":[]}' > /dev/null
body $F $A /api/studies/$SID/labels/vet-smith -X PUT > /dev/null; body $F $A /api/studies/$S2/labels/vet-smith -X DELETE > /dev/null
ok "an account's labels must be valid label names (400)" "$(code $F $A POST /api/admin/users -H "$J" -d '{"username":"vetbad","password":"VetBadPass1234","permissions":["read"],"labels":["with space"]}')" "400"
ok "...and at least one (400)" "$(code $F $A POST /api/admin/users -H "$J" -d '{"username":"vetbad","password":"VetBadPass1234","permissions":["read"],"labels":[]}')" "400"
body $F $A /api/admin/users -X POST -H "$J" -d '{"username":"vet1","password":"VetOnePass123","permissions":["read","visualize","download","labels","tags"],"labels":["vet-smith"]}' > /dev/null
VET=$(login $F vet1 VetOnePass123); VETID=$(body $F $VET /api/me | py "d['id']")
ok "the account carries its labels" "$(body $F $VET /api/me | py "d['labels']")" "['vet-smith']"
ok "its search finds the study with its label" "$(body $F $VET /api/studies | py "len(d['items'])")" "1"
ok "searching another label finds nothing" "$(body $F $VET '/api/studies?labels=urgent' | py "len(d['items'])")" "0"
ok "...nor 'without labels'" "$(body $F $VET '/api/studies?no_labels=true' | py "len(d['items'])")" "0"
ok "the series search is not offered (403)" "$(code $F $VET GET /api/series)" "403"
ok "the study with its label opens" "$(code $F $VET GET /api/studies/$SID/series)" "200"
ok "...its series and images too" "$(code $F $VET GET /api/series/$SER/instances)/$(code $F $VET GET /api/instances/a1/tags)" "200/200"
ok "...and its DICOM details" "$(code $F $VET GET /api/studies/$SID/tags)/$(code $F $VET GET /api/series/$SER/tags)" "200/200"
ok "a study without its label does not exist for it (404)" "$(code $F $VET GET /api/studies/$S2/series)" "404"
ok "...nor its DICOM details" "$(code $F $VET GET /api/studies/$S2/tags)" "404"
ok "...nor its download" "$(code $F $VET GET /api/studies/$S2/download)" "404"
ok "...while an administrator opens it" "$(code $F $A GET /api/studies/$S2/series)" "200"
ok "viewer proxy: its study is readable" "$(code $F $VET GET /dicom-web/studies/$UID_/series)" "200"
ok "viewer proxy: another study is refused (403)" "$(code $F $VET GET /dicom-web/studies/$UID2/series)" "403"
ok "viewer proxy: a series named without its study is refused (403)" "$(code $F $VET GET /dicom-web/series/1.2.3)" "403"
ok "viewer proxy: a parameter name written in %-codes is refused (Orthanc would read another study)" "$(code $F $VET GET "/dicom-web/series?StudyInstanceUID=$UID_&%30020000D=$UID2")" "403"
ok "viewer proxy: a search without a study gives an empty list" "$(body $F $VET '/dicom-web/studies?PatientID=P-001')" "[]"
ok "viewer proxy: WADO of another study is refused (403)" "$(code $F $VET GET "/wado?requestType=WADO&studyUID=$UID2&seriesUID=1.2.3&objectUID=3&contentType=image/jpeg")" "403"
ok "Weasis opens its study, not another one (404)" "$(code $F $VET GET "/api/weasis/link?study_uid=$UID_")/$(code $F $VET GET "/api/weasis/link?study_uid=$UID2")" "200/404"
ok "the labels offered are its own" "$(body $F $VET /api/labels | py "([l['name'] for l in d['labels']], d['restricted'])")" "(['vet-smith'], True)"
ok "it cannot put other labels on (403)" "$(code $F $VET PUT /api/studies/$SID/labels/urgent)" "403"
ok "the count of studies is of its own" "$(body $F $VET /api/stats | py "d['studies']")" "1"
body $F $A /api/studies/$SID/labels/vet-smith -X DELETE > /dev/null
ok "the label taken off: the study is gone for it at once (404)" "$(code $F $VET GET /api/studies/$SID/series)" "404"
body $F $A /api/studies/$SID/labels/vet-smith -X PUT > /dev/null
body $F $A /api/admin/users/$VETID -X PUT -H "$J" -d '{"labels":null}' > /dev/null
ok "every study again once its labels are taken away" "$(code $F $VET GET /api/studies/$S2/series)/$(code $F $VET GET /api/series)" "200/200"
ok "...written in the audit log" "$(body $F $A '/api/admin/audit?action=user_updated&limit=1' | py "'vet1' in d['entries'][0]['detail'] and 'labels=all' in d['entries'][0]['detail']")" "True"
ROLES=$(body $F $A /api/admin/settings | py "json.dumps([dict(r, labels=['vet-smith']) if r['key']=='viewer' else r for r in d['settings']['roles']])")
ok "a role can be limited to some labels" "$(put $A "{\"roles\":$ROLES}" | tail -1)" "200"
body $F $A /api/admin/users -X POST -H "$J" -d '{"username":"vet2","password":"VetTwoPass123","permissions":["read","visualize"],"role":"viewer"}' > /dev/null
VET2=$(login $F vet2 VetTwoPass123)
ok "...and its new users are" "$(body $F $VET2 /api/me | py "d['labels']")/$(code $F $VET2 GET /api/studies/$S2/series)" "['vet-smith']/404"
ROLES=$(body $F $A /api/admin/settings | py "json.dumps([dict(r, labels=None) for r in d['settings']['roles']])")
put $A "{\"roles\":$ROLES}" > /dev/null
ok "...the role opened again: its users see every study" "$(code $F $VET2 GET /api/studies/$S2/series)" "200"
body $F $A /api/studies/$SID/labels/vet-smith -X DELETE > /dev/null

echo "-- Notes on studies, quick dates, CSV export of the results"
ok "no note on the study yet" "$(body $F $V /api/studies/$SID/notes | py "len(d['notes'])")" "0"
N=$(body $F $V /api/studies/$SID/notes -X POST -H "$J" -d '{"text":"  owner called  "}')
ok "a note is written (trimmed), with its author" "$(echo "$N" | py "(d['notes'][-1]['text'], d['notes'][-1]['author'])")" "('owner called', '$VU')"
NID=$(echo "$N" | py "d['notes'][-1]['id']")
ok "...changed: a new version, the old one kept as history" "$(body $F $V /api/studies/$SID/notes -X POST -H "$J" -d "{\"text\":\"owner called back\",\"replaces\":$NID}" | py "[(n['text'], n['replaced']) for n in d['notes']]")" "[('owner called', True), ('owner called back', False)]"
NID2=$((NID+1))
ok "...an old version cannot be changed again (404)" "$(code $F $V POST /api/studies/$SID/notes -H "$J" -d "{\"text\":\"x\",\"replaces\":$NID}")" "404"
ok "another person cannot change or delete it (403)" "$(code $F $RD POST /api/studies/$SID/notes -H "$J" -d "{\"text\":\"x\",\"replaces\":$NID2}")/$(code $F $RD DELETE /api/studies/$SID/notes/$NID2)" "403/403"
ok "an empty note is refused (400)" "$(code $F $V POST /api/studies/$SID/notes -H "$J" -d '{"text":"   "}')" "400"
ok "...and one too long (400)" "$(code $F $V POST /api/studies/$SID/notes -H "$J" -d "{\"text\":\"$(printf 'x%.0s' $(seq 1 4001))\"}")" "400"
ok "the search results show how many notes a study has" "$(body $F $V "/api/studies?study_uid=$UID_" | py "d['items'][0].get('notes')")" "1"
has "the audit log names the patient" "$(body $F $A '/api/admin/audit?action=note_changed&limit=1')" "P-001"
ok "its author deletes it: none left, the history stays" "$(body $F $V /api/studies/$SID/notes/$NID2 -X DELETE | py "(sum(1 for n in d['notes'] if not n['replaced'] and not n['deleted_at']), len(d['notes']))")" "(0, 2)"
ok "a study the person may not see has no notes for them (404)" "$(code $F $V GET /api/studies/ffffffff-ffffffff-ffffffff-ffffffff-ffffffff/notes)" "404"
put $A '{"study_notes":false}' > /dev/null
ok "notes switched off (403)" "$(code $F $V GET /api/studies/$SID/notes)/$(body $F $V /api/me | py "d['features']['options']['notes']")" "403/False"
put $A '{"study_notes":true}' > /dev/null
CSV=$(body $F $A "/api/studies/export.csv?study_uid=$UID_")
ok "search results as CSV: a header and one row per study" "$(echo "$CSV" | head -1 | tr -d '\r' | sed 's/^\xEF\xBB\xBF//')/$(echo "$CSV" | grep -c "$UID_")" "Patient name,Patient ID,Birth date,Sex,Study date,Study time,Description,Accession number,Modalities,Series,Images,Referring physician,Institution,Labels,Notes,Server,Study UID/1"
has "...the patient is in it" "$CSV" "DOE JOHN,P-001"
ok "...it needs the download permission (403)" "$(code $F $RD GET /api/studies/export.csv)" "403"
has "...and is in the audit log, with the search" "$(body $F $A '/api/admin/audit?action=search_exported&limit=1')" "1 studies"
put $A '{"search_csv_export":false}' > /dev/null
ok "...switched off (403)" "$(code $F $A GET /api/studies/export.csv)" "403"
put $A '{"search_csv_export":true}' > /dev/null

echo "-- Settings > About"
VERSION=$(grep -m1 '^version' "$ROOT/Cargo.toml" | cut -d'"' -f2)
ok "the version, licence and project of the portal" "$(body $F $A /api/admin/about | py "(d['version'], d['license']['spdx'], d['license']['copyright'], d['repository'])")" "('$VERSION', 'BSD-3-Clause', 'Copyright (c) 2026, Huma2000', 'https://github.com/huma2000/orthanc-portal')"
ok "...each Orthanc server with its version" "$(body $F $A /api/admin/about | py "[(s['key'], s['reachable'], s['version']) for s in d['orthanc']][:1]")" "[('main', True, '1.12.10')]"
ok "...the software it is built from, with their licences" "$(body $F $A /api/admin/about | py "(len(d['third_party']['crates']) > 100, [c['licence'] for c in d['third_party']['crates'] if c['name'] == 'axum'])")" "(True, ['MIT'])"
ok "...the notices as plain text" "$(body $F $A /api/admin/about/third-party-licenses | head -1)" "Third-party software in Orthanc Portal"
ok "...administrators only (403)" "$(code $F $V GET /api/admin/about)/$(code $F $V GET /api/admin/about/third-party-licenses)" "403/403"

echo "-- Configuration > System and Jobs"
ok "System: version and counts" "$(body $F $A /api/admin/system | py "d['system']['version']+' '+str(d['statistics']['CountStudies'])")" "1.12.10 1"
ok "...the plugins with their version" "$(body $F $A /api/admin/system | py "','.join(p['name']+'='+p['version'] for p in d['plugins'])")" "dicom-web=1.0,ohif=1.0,explorer.html=1.0"
ok "...the log level can be changed" "$(body $F $A /api/admin/system/log-level -X PUT -H "$J" -d '{"level":"verbose"}' > /dev/null; body $F $A /api/admin/system | py "d['log_level']")" "verbose"
ok "...only to known levels (400)" "$(code $F $A PUT /api/admin/system/log-level -H "$J" -d '{"level":"loud"}')" "400"
ok "...metrics as text" "$(body $F $A /api/admin/system/metrics)" "orthanc_count_studies 1"
ok "...administrators only (403)" "$(code $F $V GET /api/admin/system)" "403"
# Orthanc's log: read by the portal from the folder of Settings > Orthanc (Orthanc's API cannot send it)
ok "Orthanc log: not set up, the page says so" "$(body $F $A /api/admin/system/log | py "str(d['configured'])")" "False"
LOGDIR="$WORK/orthanc-logs"; mkdir -p "$LOGDIR"
printf 'I1118 10:00:00.000001 MAIN main.cpp:1] Orthanc version: 1.12.10\nW1118 10:00:01.000001 MAIN x.cpp:2] A warning\nE1118 10:00:02.000001 HTTP-1 y.cpp:3] An error\n' > "$LOGDIR/Orthanc.log.20261118-100000.1"
printf 'I1117 old start\n' > "$LOGDIR/Orthanc.log.20261117-090000.1"; touch -d '2026-11-17 09:00' "$LOGDIR/Orthanc.log.20261117-090000.1" 2>/dev/null
printf 'secret' > "$LOGDIR/notes.txt"
LOGDIR_NATIVE=$(cd "$LOGDIR" && (pwd -W 2>/dev/null || pwd))
put $A "{\"orthanc_log_dir\":\"$LOGDIR_NATIVE\"}" > /dev/null
ok "...set up: the newest file, its last lines" "$(body $F $A /api/admin/system/log | py "d['file']+' '+str(len(d['lines']))+' '+d['lines'][-1][:1]")" "Orthanc.log.20261118-100000.1 3 E"
ok "...the log files of the folder only (not notes.txt)" "$(body $F $A /api/admin/system/log | py "','.join(f['name'] for f in d['files'])")" "Orthanc.log.20261118-100000.1,Orthanc.log.20261117-090000.1"
ok "...another file of the list can be chosen" "$(body $F $A '/api/admin/system/log?file=Orthanc.log.20261117-090000.1' | py "d['lines'][0]")" "I1117 old start"
ok "...but nothing else (404)" "$(code $F $A GET '/api/admin/system/log?file=notes.txt')/$(code $F $A GET '/api/admin/system/log?file=..%2F..%2Fportal.db')" "404/404"
ok "...the number of lines is limited to what was asked" "$(body $F $A '/api/admin/system/log?lines=10' | py "str(len(d['lines']))")" "3"
has "...download of the whole file" "$(body $F $A '/api/admin/system/log/download?file=Orthanc.log.20261118-100000.1')" "An error"
has "...each read is in the audit log" "$(body $F $A '/api/admin/audit?limit=5')" "orthanc_log_read"
ok "...administrators only (403)" "$(code $F $V GET /api/admin/system/log)" "403"
ok "...a folder that does not exist: a clear 400" "$(put $A '{"orthanc_log_dir":"/no/such/folder"}' > /dev/null; code $F $A GET /api/admin/system/log)" "400"
put $A '{"orthanc_log_dir":""}' > /dev/null
ok "reading Orthanc's API is off by default (403)" "$(code $F $A GET '/api/admin/orthanc?path=/system')" "403"
put $A '{"raw_api":true}' > /dev/null
ok "...switched on: GET of an address" "$(body $F $A '/api/admin/orthanc?path=/system' | py "d['Version']")" "1.12.10"
ok "...never files (400)" "$(code $F $A GET '/api/admin/orthanc?path=/instances/a1/file')" "400"
ok "...no climbing out (400)" "$(code $F $A GET '/api/admin/orthanc?path=/studies/../system')" "400"
put $A '{"raw_api":false,"system_page":false}' > /dev/null
ok "System switched off (403)" "$(code $F $A GET /api/admin/system)" "403"
put $A '{"system_page":true}' > /dev/null
ok "Jobs: every Orthanc job" "$(body $F $A /api/admin/jobs | py "str(len(d) > 0)+' '+str(all('state' in j for j in d))")" "True True"
JOBID=$(body $F $A /api/admin/jobs | py "d[0]['id']")
ok "...a job can be cancelled" "$(code $F $A POST /api/admin/jobs/$JOBID/cancel)/$(tail -1 "$WORK/job_action.log" | py "d['action']")" "200/cancel"
ok "...only known actions (400)" "$(code $F $A POST /api/admin/jobs/$JOBID/explode)" "400"
ok "...administrators only (403)" "$(code $F $S GET /api/admin/jobs)" "403"

echo "-- viewers, labels switched off, formatting, custom CSS"
ok "the other viewers follow Orthanc's plugins (none here)" "$(feat $V "' '.join(str(d['features']['viewers'][k]) for k in ('stone','volview','wsi'))")" "False False False"
put $A '{"stone_viewer":"on","ohif_modes":["viewer","tmtv"],"meddream_url":"https://md.example.com/?study={study_uid}"}' > /dev/null
ok "...or are switched on: Stone, the OHIF modes, MedDream" "$(feat $V "str(d['features']['viewers']['stone'])+' '+','.join(d['features']['viewers']['ohif_modes'])+' '+d['features']['viewers']['meddream_url']")" "True viewer,tmtv https://md.example.com/?study={study_uid}"
ok "...the Stone viewer is reached through the portal" "$(code $F $V GET /stone-webviewer/index.html)" "200"
ok "...with the viewer permission (401 signed out)" "$(curl -s -o /dev/null -w '%{http_code}' $F/stone-webviewer/index.html)" "401"
ok "...never through the internet listener (404)" "$(curl -s -o /dev/null -w '%{http_code}' $G/stone-webviewer/index.html)" "404"
ok "...VolView is not, while it is off" "$(put $A '{"volview_viewer":"off"}' > /dev/null; code $F $V GET /volview/index.html)" "404"
ok "an unsafe MedDream address is refused (400)" "$(put $A '{"meddream_url":"javascript:alert(1)//{study_uid}"}' | tail -1)" "400"
put $A '{"stone_viewer":"auto","volview_viewer":"auto","ohif_modes":["viewer"],"meddream_url":""}' > /dev/null
put $A '{"labels_enabled":false}' > /dev/null
ok "labels switched off: no labels list (403)" "$(code $F $V GET /api/labels)" "403"
ok "...no putting labels on (403)" "$(code $F $A PUT /api/studies/$SID/labels/urgent)" "403"
ok "...a label filter in an old link is ignored" "$(body $F $V '/api/studies?labels=urgent' > /dev/null; tail -1 "$WORK/find.log" | py "str('Labels' in d)")" "False"
ok "...the users are told" "$(feat $V "str(d['features']['options']['labels'])")" "False"
put $A '{"labels_enabled":true}' > /dev/null
ok "dates are written 17-05-2024 by default" "$(curl -s $G/api/public | py "d['format']['date']")" "dmy_dashes"
put $A '{"date_format":"dmy","name_format":"first_last"}' > /dev/null
ok "the date and name formats reach every user" "$(feat $V "d['features']['format']['date']+' '+d['features']['format']['name']")" "dmy first_last"
ok "...and the invitation page" "$(curl -s $G/api/public | py "d['format']['date']")" "dmy"
put $A '{"date_format":"dmy_dashes","name_format":"last_first"}' > /dev/null
ok "no custom CSS: no extra style sheet" "$(curl -s $F/ | grep -c 'custom.css')" "0"
put $A '{"custom_css":".simple-head { border-bottom: 3px solid #c00; }"}' > /dev/null
has "custom CSS: the page links it" "$(curl -s $F/)" "/branding/custom.css?v="
has "...the invitation page too" "$(curl -s $G/s/$MS_TOKEN)" "/branding/custom.css?v="
ok "...served as CSS" "$(curl -s $F/branding/custom.css)" ".simple-head { border-bottom: 3px solid #c00; }"
ok "...nothing that loads from elsewhere (400)" "$(put $A '{"custom_css":"@import url(https://evil.example.com/x.css);"}' | tail -1)" "400"
put $A '{"custom_css":""}' > /dev/null
ok "download names follow the template" "$(put $A '{"download_name_template":"{patient_name}_{study_date}"}' > /dev/null; curl -s -D - -o /dev/null -H "Cookie: portal_session=$GT" $F/api/studies/$SID/download | grep -i '^content-disposition' | tr -d '\r')" "content-disposition: attachment; filename=\"DOE_JOHN_20240517.zip\""
put $A '{"download_name_template":"{patient_id}_{study_date}_{id}"}' > /dev/null

# hold_port PORT -> keeps 127.0.0.1:PORT busy (as "another program" would) until killed
hold_port() { "$PYTHON3" -c "import socket,time;s=socket.socket();s.bind(('127.0.0.1',$1));s.listen();time.sleep(60)" & sleep 0.5; }
A=$(login $F admin SuperSecret123)
put $A '{"bind_addr":"127.0.0.1:18090"}' > /dev/null      # saved in the database
portal_stop
hold_port 18090; HOLDER=$!
portal_start
ok "saved port busy at start-up -> falls back to BIND_ADDR" "$(curl -s -o /dev/null -w '%{http_code}' $F/healthz)" "200"
has "...and says so in the log" "$(cat "$WORK/portal.log")" "Falling back to 127.0.0.1:18080 (BIND_ADDR)"
kill $HOLDER 2>/dev/null; portal_stop
hold_port 18080; HOLDER=$!
portal_start BIND_ADDR=127.0.0.1:18080 LISTENERS_FROM_ENV=true
has "BIND_ADDR busy -> clear error telling how to choose another port" "$(cat "$WORK/portal.log")" "choose a free one with BIND_ADDR"
kill $HOLDER 2>/dev/null; portal_stop
# The database still holds 18090; with LISTENERS_FROM_ENV the environment wins on every start.
portal_start LISTENERS_FROM_ENV=true BIND_ADDR=127.0.0.1:18095 REMOTE_BIND_ADDR=127.0.0.1:18096
F=http://127.0.0.1:18095; G=http://127.0.0.1:18096
A=$(login $F admin SuperSecret123)
ok "LISTENERS_FROM_ENV: the environment wins over the saved port" "$(curl -s -o /dev/null -w '%{http_code}' $F/healthz)/$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 http://127.0.0.1:18090/healthz)" "200/000"
ok "...the internet listener too" "$(curl -s -o /dev/null -w '%{http_code}' $G/healthz)" "200"
ok "...Settings knows the addresses are locked" "$(sview "str(d['listeners_from_env'])+' '+d['settings']['bind_addr']")" "True 127.0.0.1:18095"
OUT=$(put $A '{"bind_addr":"127.0.0.1:18097"}')
ok "...changing an address from Settings is refused (400)" "$(echo "$OUT" | tail -1)" "400"
has "...with a message pointing to INTRANET_PORT" "$OUT" "INTRANET_PORT"
ok "...other settings can still be saved" "$(put $A '{"session_hours":11,"bind_addr":"127.0.0.1:18095"}' | tail -1)" "200"
F=http://127.0.0.1:18080; G=http://127.0.0.1:18081

echo; echo "RESULT: $PASS passed, $FAIL failed$([ "$SKIP" -gt 0 ] && echo ", $SKIP skipped")"
stack_stop
[ "$FAIL" -eq 0 ]
