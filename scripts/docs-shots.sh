#!/usr/bin/env bash
# Makes the screenshots of docs/images from sample data, in the light and the dark theme.
# Usage: KARTARO_HOME=<empty folder> scripts/docs-shots.sh <kartaro binary with the screenshot feature> <output folder> [name...]
#   A name is <name> (the two themes) or <name>-light / <name>-dark (one theme). No name: all the images.
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: KARTARO_HOME=<empty folder> $0 <kartaro binary> <output folder> [name...]" >&2; exit 1; }
# An absolute path, because the code step runs in the sample repo.
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
out=$2
root=$(cd "$(dirname "$0")/.." && pwd)
[ -n "${KARTARO_HOME:-}" ] || { echo "set KARTARO_HOME to an empty folder" >&2; exit 1; }
[ ! -e "$KARTARO_HOME/kartaro.db" ] || { echo "KARTARO_HOME has a board: set it to an empty folder" >&2; exit 1; }
shift 2
# The names of this run: `<name>` is the two themes, `<name>-light` / `<name>-dark` is one theme.
# Empty: all the images. The `if` keeps a run without names safe with `set -u` on the bash 3.2
# of macOS.
if [ $# -gt 0 ]; then
# `ONLY` names the images to make, for example `ONLY="board task-dark"`.
    only="$*"
else
    only=""
fi

# One capture: `capture <name> <arguments of the app...>`. `run_captures` runs the lines below
# two times: with CAP_MODE=list it only collects the names (for the check of ONLY), with
# CAP_MODE=run it captures the selected images. One line per image, so that each name is in one
# place only.
all_names=""
made=""
capture() {
    local name=$1
    if [ "$CAP_MODE" = list ]; then
        if [ "$theme" = light ]; then
            all_names="$all_names $name"
        fi
        return
    fi
    if selected "$name"; then
        shift
        made="$made $out/$name-$theme.png"
        "$bin" --theme "$theme" --screenshot "$out/$name-$theme.png" "$@"
    fi
}

# True when this run captures <name> in the current theme. No name on the command line selects
# every image.
selected() {
    if [ -z "$only" ]; then
        return 0
    fi
    case " $only " in
        *" $1 "* | *" $1-$theme "*) return 0 ;;
    esac
    return 1
}

run_captures() {
    for theme in light dark; do
        capture board --project api
        capture switcher --project checkout --open switcher
        capture task --project api --open api#2
        capture code --project api --open api#5
        capture settings --project api --open settings
        capture overview --open overview
        capture waiting --open waiting
        capture review --open review
        capture group --project api --group priority
        capture filter --project api --filter "tag:ux is:open"
        capture select --project api --select api#1,api#2
        capture quick-add --open quick-add
        capture help --project api --open help
        capture guide --open guide
        capture my-tasks --open my-tasks
        capture palette --project api --open palette
        capture activity --project api --activity
        capture code-image --project api --open api#5@assets/icon.png
        # The team of agents on "checkout".
        capture team-board --project checkout
        capture team --project checkout --open team
        capture team-member --project checkout --open team-member
        capture agents --open agents
        capture workflow --open workflow
        capture plan-goal --open plan
        capture plan --project checkout --open plan-page
        capture plan-review --project checkout --open plan-page-review
        capture plan-options --project checkout --open plan-page-options
        capture plans --project checkout --open plans
        capture plans-timeline --project checkout --open plans-timeline
        capture plan-progress --project checkout --open plan-progress
        capture plan-timeline --project checkout --open plan-timeline
        capture plan-graph --project checkout --open plan-graph
        capture plan-change --project checkout --open plan-change
        capture plan-change-request --project checkout --open plan-change-request
        capture plan-change-working --project checkout --open plan-change-working
        capture plan-change-error --project web --open plan-change-error
        capture costs --open costs
        capture schedules --open schedules
        capture schedules-month --open schedules-month
        capture team-task --project checkout --open checkout#9
        capture team-code --project checkout --open checkout#13
    done
}

# The check of the names runs before the script makes the sample data, so that a wrong name
# opens no window.
CAP_MODE=list
run_captures
for requested in ${1+"$@"}; do
    base=$requested
    case $requested in
        *-light | *-dark) base=${requested%-*} ;;
    esac
    case " $all_names " in
        *" $base "*) ;;
        *)
            echo "unknown image name '$requested'" >&2
            echo "valid names:$all_names" >&2
            echo "a name is <name> (the two themes) or <name>-light / <name>-dark (one theme)" >&2
            exit 1
            ;;
    esac
done

"$bin" project add api --name "API" --no-link >/dev/null
"$bin" project add web --name "Web app" --no-link >/dev/null
"$bin" add "Write onboarding docs" -p api --status backlog --tags docs >/dev/null
"$bin" add "Fix login timeout" -p api --tags auth,bug --priority P1 -d $'## Problem\n\nUsers see a **timeout** after 15 min.\n\n- Check the `session` TTL\n- Add a *refresh* token\n\nSee [the docs](https://example.com/docs).' >/dev/null
"$bin" comment api#2 'Reproduced with `curl` on **staging**.' >/dev/null
"$bin" add "Add rate limit to public endpoints" -p api --tags infra --priority P0 >/dev/null
"$bin" add "Rotate API keys" -p api --tags security --waits-on api#3 >/dev/null
"$bin" add "Release 1.0" -p api --status review --priority P1 >/dev/null
"$bin" add "Set up CI" -p api --status done >/dev/null
"$bin" add "Update error messages" -p api --tags ux --priority P2 >/dev/null
"$bin" add "Dark mode" -p web --tags ui >/dev/null
# Human-only cards, so that the view "My tasks" is not empty.
"$bin" add "Check the copy of the settings page" -p api --tags ux --human >/dev/null
"$bin" add "Plan the launch post" -p web --tags marketing --human >/dev/null

# A small git repo with the code of api#5 ("Release 1.0") on a branch, for the code panel.
repo="$KARTARO_HOME/repo"
mkdir -p "$repo/src"
g() { git -C "$repo" -c user.name=claude-code -c user.email=agent@example.com "$@" >/dev/null; }
g init -q -b main
cat >"$repo/Cargo.toml" <<'TOML'
[package]
name = "api"
version = "0.9.0"
edition = "2024"
TOML
cat >"$repo/src/server.rs" <<'RS'
use std::time::Duration;

/// The settings of the HTTP server.
pub struct Config {
    pub port: u16,
    pub timeout: Duration,
}

impl Config {
    pub fn new() -> Self {
        Self { port: 8080, timeout: Duration::from_secs(30) }
    }
}

pub fn banner(config: &Config) -> String {
    format!("api listening on port {}", config.port)
}
RS
g add -A
g commit -q -m "Start the API server"
g checkout -q -b release-1.0
sed -i.bak 's/version = "0.9.0"/version = "1.0.0"/' "$repo/Cargo.toml" && rm "$repo/Cargo.toml.bak"
cat >"$repo/CHANGELOG.md" <<'MD'
# Changelog

## 1.0.0

- Read the port from `API_PORT`.
- Show the version in the start banner.
MD
g add -A
g commit -q -m "Bump the version to 1.0.0"
cat >"$repo/src/server.rs" <<'RS'
use std::env;
use std::time::Duration;

/// The settings of the HTTP server.
pub struct Config {
    pub port: u16,
    pub timeout: Duration,
}

impl Config {
    /// Reads the port from `API_PORT`. The default is 8080.
    pub fn from_env() -> Self {
        let port = env::var("API_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8080);
        Self { port, timeout: Duration::from_secs(30) }
    }
}

pub fn banner(config: &Config) -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!("api {version} listening on port {}", config.port)
}
RS
g commit -q -a -m "Read the port from API_PORT"
# The round of api#5 gets an image file, for the capture of the code panel with an image.
mkdir -p "$repo/assets"
cp "$root/crates/gui/assets/icon.png" "$repo/assets/icon.png"
g add -A
g commit -q -m "Add the app icon"
(cd "$repo" && "$bin" code api#5 --branch release-1.0 --base main >/dev/null)

# The repo of the project "checkout": a team of agents works on it. Two branches are the code of
# the cards in review.
shop="$KARTARO_HOME/checkout"
mkdir -p "$shop/src/cart" "$shop/src/coupons" "$shop/tests"
c() { git -C "$shop" -c user.name=claude-code -c user.email=agent@example.com "$@" >/dev/null; }
c init -q -b main
cat >"$shop/Cargo.toml" <<'TOML'
[package]
name = "checkout"
version = "2.4.0"
edition = "2024"

[dependencies]
tokio = { version = "1", features = ["full"] }
sqlx = { version = "0.8", features = ["postgres", "runtime-tokio"] }
TOML
cat >"$shop/src/cart/merge.rs" <<'RS'
use crate::cart::{Cart, CartError, Line};

/// Merges the cart of a guest into the cart of the user that signs in.
pub fn merge(cart: &Cart, other: &Cart) -> Result<Cart, CartError> {
    let mut merged = cart.clone();
    for item in &other.items {
        match merged.items.iter_mut().find(|l| l.product == item.product) {
            Some(line) => line.qty += item.qty,
            None => merged.items.push(Line { product: item.product, qty: item.qty }),
        }
    }
    Ok(merged)
}

/// Saves the merged cart. Two tabs can call this at the same time.
pub async fn save(pool: &sqlx::PgPool, cart: &Cart) -> Result<(), CartError> {
    sqlx::query("UPDATE carts SET items = $1 WHERE id = $2")
        .bind(serde_json::to_value(&cart.items)?)
        .bind(cart.id)
        .execute(pool)
        .await?;
    Ok(())
}
RS
cat >"$shop/src/coupons/apply.rs" <<'RS'
use crate::coupons::{Coupon, CouponError};

/// Applies a coupon to a total. The total is in cents.
pub fn apply(coupon: &Coupon, total: i64) -> Result<i64, CouponError> {
    if coupon.value < 0 {
        return Err(CouponError::Negative);
    }
    let discount = total * i64::from(coupon.value) / 100;
    Ok(total - discount)
}
RS
cat >"$shop/tests/cart_test.rs" <<'RS'
use checkout::cart::{Cart, Line};

#[test]
fn merge_adds_the_new_items() {
    let cart = Cart { id: 1, items: vec![Line { product: 7, qty: 1 }] };
    let guest = Cart { id: 2, items: vec![Line { product: 8, qty: 2 }] };
    let merged = checkout::cart::merge(&cart, &guest).unwrap();
    assert_eq!(merged.items.len(), 2);
}
RS
cat >"$shop/tests/coupons_test.rs" <<'RS'
use checkout::coupons::{apply, Coupon};

#[test]
fn a_coupon_of_10_percent() {
    let coupon = Coupon { code: "WELCOME10".into(), value: 10 };
    assert_eq!(apply(&coupon, 4000).unwrap(), 3600);
}
RS
echo "pub mod cart;
pub mod coupons;" >"$shop/src/lib.rs"
echo "pub struct Cart { pub id: i64, pub items: Vec<Line> }
pub struct Line { pub product: i64, pub qty: i64 }
#[derive(Debug)]
pub struct CartError;
pub mod merge;" >"$shop/src/cart/mod.rs"
echo "pub struct Coupon { pub code: String, pub value: u8 }
#[derive(Debug, PartialEq)]
pub enum CouponError { Negative }
pub mod apply;" >"$shop/src/coupons/mod.rs"
c add -A
c commit -q -m "Start the checkout service"
c remote add origin https://github.com/acme/checkout.git
# The branch of checkout#13 "Fix the race in the cart merge".
c checkout -q -b fix/cart-merge-race
cat >"$shop/src/cart/merge.rs" <<'RS'
use crate::cart::{Cart, CartError, Line};

/// Merges the cart of a guest into the cart of the user that signs in.
pub fn merge(cart: &Cart, other: &Cart) -> Result<Cart, CartError> {
    let mut merged = cart.clone();
    for item in &other.items {
        match merged.items.iter_mut().find(|l| l.product == item.product) {
            Some(line) => line.qty += item.qty,
            None => merged.items.push(Line { product: item.product, qty: item.qty }),
        }
    }
    Ok(merged)
}

/// Saves the merged cart. Two tabs can call this at the same time, so the row is locked.
pub async fn save(pool: &sqlx::PgPool, cart: &Cart) -> Result<(), CartError> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT id FROM carts WHERE id = $1 FOR UPDATE").bind(cart.id).execute(&mut *tx).await?;
    sqlx::query("UPDATE carts SET items = $1 WHERE id = $2")
        .bind(serde_json::to_value(&cart.items)?)
        .bind(cart.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
RS
c commit -q -a -m "Lock the cart row before the merge"
cat >>"$shop/tests/cart_test.rs" <<'RS'

#[test]
fn two_tabs_add_the_same_item() {
    let cart = Cart { id: 1, items: vec![Line { product: 7, qty: 1 }] };
    let tab = Cart { id: 1, items: vec![Line { product: 7, qty: 1 }] };
    let merged = checkout::cart::merge(&cart, &tab).unwrap();
    assert_eq!(merged.items.len(), 1);
    assert_eq!(merged.items[0].qty, 2);
}
RS
c commit -q -a -m "Test two tabs that add the same item"
# The branch of checkout#14 "Reject coupons below zero".
c checkout -q main
c checkout -q -b fix/coupon-below-zero
cat >"$shop/src/coupons/apply.rs" <<'RS'
use crate::coupons::{Coupon, CouponError};

/// Applies a coupon to a total. The total is in cents.
pub fn apply(coupon: &Coupon, total: i64) -> Result<i64, CouponError> {
    if coupon.value < 0 {
        return Err(CouponError::Negative);
    }
    let discount = total * i64::from(coupon.value) / 100;
    Ok(total - discount)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coupon_below_zero_is_rejected() {
        let coupon = Coupon { code: "BUG".into(), value: 0 };
        assert_eq!(apply(&coupon, 1000), Err(CouponError::Negative));
    }
}
RS
cat >>"$shop/tests/coupons_test.rs" <<'RS'

#[test]
fn a_coupon_below_zero_is_rejected() {
    let coupon = Coupon { code: "BUG".into(), value: 0 };
    assert_eq!(apply(&coupon, 1000).is_err(), true);
}
RS
c commit -q -a -m "Reject a coupon below zero"
c checkout -q main
# The cards, the runs, the plans, the schedules and 30 days of cost.
python3 "$root/scripts/docs-team-seed.py" "$KARTARO_HOME" "$shop"

# An agent takes api#3 (P0) and api#2 (P1), then asks a question on api#2.
call() { printf '{"jsonrpc":"2.0","id":%s,"method":"tools/call","params":{"name":"%s","arguments":%s}}\n' "$1" "$2" "$3"; }
{
    printf '%s\n' '{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"1.0"}}}'
    printf '%s\n' '{"jsonrpc":"2.0","method":"notifications/initialized"}'
    call 1 next_task '{"project":"api"}'
    call 2 next_task '{"project":"api"}'
    # ask_human blocks: a short timeout lets the script go on.
    call 3 ask_human '{"id":"api#2","timeout_s":1,"questions":[{"header":"Timeout","question":"The session timeout is 15 min. What do we do?","options":[{"label":"60 min","description":"Change the timeout to 60 minutes"},{"label":"Refresh token","description":"Keep 15 min and refresh the token in the background"}]},{"header":"Clients","question":"Which clients get the change?","multi_select":true,"options":[{"label":"Web"},{"label":"iOS"},{"label":"Android"}]}]}'
    sleep 2
} | "$bin" mcp >/dev/null

CAP_MODE=run
run_captures

# The docs show the images at 1400 px. A capture of 2800 px is too heavy for a page of GitHub.
# A small window (the quick add) stays at its size: an enlarged capture is not sharp.
# Only the images of this run: the other files of the output folder stay as they are.
for image in $made; do
    if command -v sips >/dev/null; then
        width=$(sips -g pixelWidth "$image" | awk '/pixelWidth/{print $2}')
        # Keep a width of 1400 px.
        if [ "$width" -gt 1400 ]; then sips --resampleWidth 1400 "$image" >/dev/null; fi
    else
        # ImageMagick, on Linux. `>` changes only a larger image.
        magick "$image" -resize '1400x>' "$image"
    fi
done
