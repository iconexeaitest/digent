#!/usr/bin/env bash
# Checks docker-compose.yml the way a new user meets it, in a folder of its own.
#   tests/compose.sh            builds the image first
#   tests/compose.sh --built    uses the image digent:2.1 that is there
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
if docker inspect digent > /dev/null 2>&1; then echo "A container named digent exists here; nothing was tested"; exit 1; fi
[ "${1:-}" = --built ] || docker build -t digent:2.1 "$root"
work=$(mktemp -d)
cd "$work"
cp "$root/docker-compose.yml" "$root/.env.example" .
port=18080 base=http://localhost:18080 pass='purple tractor nine lamps'
key=dummy-compose-key-for-tests
trap 'docker compose down -t 5 > /dev/null 2>&1 || true; rm -rf "$work"' EXIT
ok() { echo "ok   $1"; }
bad() { echo "FAIL $1"; docker compose logs --tail 30 || true; exit 1; }
code() { curl -s -o "$work/out" -w '%{http_code}' --noproxy '*' "$@"; }
json=(-H 'Content-Type: application/json' -H "Origin: $base")

cp .env.example .env
if docker compose up -d > refused 2>&1; then bad "It started without a key"; fi
grep -q 'set DIGENT_API_KEY' refused || bad "The refusal does not name DIGENT_API_KEY"
ok "Without DIGENT_API_KEY it does not start, and says why"

owner=$(id -u); [ "$owner" != 0 ] || owner=10001
sed -i "s|^DIGENT_API_KEY=.*|DIGENT_API_KEY=$key|; s|^DIGENT_PORT=.*|DIGENT_PORT=$port|; s|^DIGENT_PUBLIC_URL=.*|DIGENT_PUBLIC_URL=$base|; s|^DIGENT_UID=.*|DIGENT_UID=$owner|; s|^DIGENT_GID=.*|DIGENT_GID=$owner|" .env
mkdir digent-config; [ "$(id -u)" != 0 ] || chown "$owner:$owner" digent-config
docker compose up -d --no-build > /dev/null 2>&1 || bad "docker compose up"
for i in $(seq 40); do [ "$(code $base/healthz)" = 200 ] && break; sleep 0.5; done
[ "$(code $base/healthz)" = 200 ] || bad "It does not answer"
ok "It starts and answers on port $port"
docker exec digent /usr/local/bin/digent health || bad "Health command"
[ "$(docker inspect -f '{{.Config.Healthcheck.Test}}' digent)" = '[CMD /usr/local/bin/digent health]' ] || bad "No health check in the image"
ok "The health check works inside the container"

who='{"username":"asha","name":"Asha","email":"","password":"'$pass'","key":"KEY"}'
c=$(code "${json[@]}" -d "${who/KEY/wrong}" $base/api/auth/setup); [ "$c" = 403 ] || [ "$c" = 401 ] || bad "A wrong key gave $c"
ok "The first page refuses a wrong key ($c)"
c=$(code "${json[@]}" -d "${who/KEY/$key}" $base/api/auth/setup); [ "$c" = 200 ] || bad "The right key gave $c: $(cat out)"
c=$(code -c jar "${json[@]}" -d '{"username":"asha","password":"'"$pass"'"}' $base/api/auth/login); [ "$c" = 200 ] || bad "Sign-in gave $c: $(cat out)"
[ "$(code $base/api/status)" = 401 ] || bad "The API answers without sign-in"
ok "The right key makes the admin, who can sign in; others get 401"

[ "$(docker inspect -f '{{.HostConfig.ReadonlyRootfs}} {{.HostConfig.CapDrop}} {{.HostConfig.SecurityOpt}} {{.Config.User}}' digent)" = "true [ALL] [no-new-privileges:true] $owner:$owner" ] || bad "Container limits"
if docker exec digent /bin/sh -c true > /dev/null 2>&1; then bad "There is a shell in the image"; fi
[ "$(docker port digent 8080)" = "127.0.0.1:$port" ] || bad "Published on $(docker port digent 8080)"
ok "Read-only, no privileges, no shell, user $owner, only this PC can reach it"

ls digent-config/digent.toml digent-config/sources.toml digent-config/data/digent.db > /dev/null || bad "Files in digent-config"
docker compose down -t 10 > /dev/null 2>&1; docker compose up -d --no-build > /dev/null 2>&1
for i in $(seq 40); do [ "$(code $base/healthz)" = 200 ] && break; sleep 0.5; done
c=$(code "${json[@]}" -d '{"username":"asha","password":"'"$pass"'"}' $base/api/auth/login); [ "$c" = 200 ] || bad "After a new container, sign-in gave $c"
ok "A new container keeps users and data"
echo 'nine lamps purple tractor' | docker compose run -T --rm digent reset-password asha > /dev/null 2>&1 || bad "reset-password"
c=$(code "${json[@]}" -d '{"username":"asha","password":"'"$pass"'"}' $base/api/auth/login); [ "$c" = 401 ] || bad "The old password gave $c"
c=$(code "${json[@]}" -d '{"username":"asha","password":"nine lamps purple tractor"}' $base/api/auth/login); [ "$c" = 200 ] || bad "The new password gave $c"
ok "reset-password works beside the running container"
if grep -rqs "$key" digent-config; then bad "The key was written to a file"; fi
ok "The key is in no file of digent-config"
docker compose logs | grep -iE "$key|$pass|nine lamps purple" && bad "A secret is in the log"
ok "No key or password in the log"
