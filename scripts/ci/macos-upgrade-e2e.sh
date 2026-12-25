#!/usr/bin/env bash
set -euo pipefail

new_binary=${1:?usage: macos-upgrade-e2e.sh <new-binary>}
runner_temp=${RUNNER_TEMP:?RUNNER_TEMP must be set}
if [[ ! -x "$new_binary" ]]; then
  echo "Current build is not an executable: $new_binary" >&2
  exit 1
fi

unset TMUX TMUX_PANE CLAUDE_CODE_ENTRYPOINT

asset_name=armyknife-aarch64-apple-darwin.tar.gz
e2e_root="$runner_temp/armyknife-macos-upgrade-e2e"
latest_dir="$e2e_root/latest"
previous_dir="$e2e_root/previous"
install_dir="$e2e_root/install/bin"
installed_binary="$install_dir/a"

export HOME="$e2e_root/home"
export XDG_CONFIG_HOME="$e2e_root/config"
export XDG_CACHE_HOME="$e2e_root/cache"

mkdir -p "$HOME" "$XDG_CONFIG_HOME/armyknife" "$XDG_CACHE_HOME/armyknife" "$latest_dir" "$previous_dir" "$install_dir"

# Disable notifications that need a user session or notification service.
cat > "$XDG_CONFIG_HOME/armyknife/e2e.yaml" << 'YAML'
notification:
  enabled: false
YAML

# Keeping one path lets each new process observe the atomic replacement.
cp "$new_binary" "$installed_binary"
chmod +x "$installed_binary"

run_with_timeout() {
  local timeout_seconds=$1
  shift

  python3 -c 'import subprocess, sys; subprocess.run(sys.argv[2:], timeout=int(sys.argv[1]), check=True)' \
    "$timeout_seconds" "$@"
}

# gh does not retry downloads itself. Only the successful attempt's stdout is passed on,
# because a failed `gh api` also writes the error body there.
retry() {
  local delay
  local output

  for delay in 1 2 4 8 16; do
    if output=$("$@"); then
      printf '%s\n' "$output"
      return 0
    fi
    echo "Retrying in ${delay}s: $*" >&2
    sleep "$delay"
  done
  output=$("$@") || return
  printf '%s\n' "$output"
}

# For commands that make `a` fetch from GitHub. Only a failed fetch is retried, so that a
# retry cannot hide a bug in `a`. The output decides, because `a` exits 0 when an
# automatic update fails. Earlier attempts go to stderr, out of the caller's capture.
retry_fetch() {
  local delay
  local output
  local status

  for delay in 1 2 4 8 16 0; do
    status=0
    output=$("$@" 2>&1) || status=$?
    if ((delay == 0)) || ! grep -Eq 'HttpStatusError: .* failed with status 5[0-9]{2}|TransportError: |IoError: (request or response body error|error decoding response body)' <<< "$output"; then
      printf '%s\n' "$output"
      return "$status"
    fi
    printf '%s\n' "$output" >&2
    echo "Retrying in ${delay}s: $*" >&2
    sleep "$delay"
  done
}

binary_version() {
  "$1" --version | awk '{print $NF}'
}

version_is_less() {
  python3 -c 'import sys; left = tuple(map(int, sys.argv[1].split("."))); right = tuple(map(int, sys.argv[2].split("."))); sys.exit(0 if left < right else 1)' \
    "$1" "$2"
}

version_after_latest_update() {
  if version_is_less "$1" "$2"; then
    printf '%s' "$2"
  else
    printf '%s' "$1"
  fi
}

# Do not call this in a condition: bash would then ignore a failed API call.
prepare_update_lookup() {
  local lookup_name=$1
  local release_data
  local tag
  local has_asset

  release_data=$(retry run_with_timeout 15 gh api "repos/fohte/armyknife/releases/latest")
  tag=$(jq -r '.tag_name' <<< "$release_data")
  has_asset=$(jq --arg asset_name "$asset_name" 'any(.assets[]; .name == $asset_name)' <<< "$release_data")
  expected_update_version=$(version_after_latest_update "$build_version" "${tag#v}")

  can_run_lookup=true
  # Skip rather than wait for a pending asset: waiting holds the macOS runner the release build needs.
  if [[ "$expected_update_version" != "$build_version" && "$has_asset" != true ]]; then
    can_run_lookup=false
    echo "::warning::Skipping the $lookup_name update lookup: the latest release $tag has not published $asset_name"
  fi
}

restore_build_binary() {
  # Later checks must run the build after an update replaces the install path.
  # Renaming a new inode avoids reusing the vnode whose cached signature no longer matches its contents.
  local replacement

  replacement=$(mktemp "$install_dir/a.XXXXXX")
  if ! cp "$new_binary" "$replacement" || ! chmod +x "$replacement"; then
    rm "$replacement"
    return 1
  fi
  if ! mv -f "$replacement" "$installed_binary"; then
    rm "$replacement"
    return 1
  fi
  if ! cmp -s "$installed_binary" "$new_binary"; then
    echo "Restored installed binary does not match the build binary" >&2
    return 1
  fi
}

assert_binary_version() {
  local binary=$1
  local expected_version=$2
  local actual_version

  actual_version=$(binary_version "$binary")
  if [[ "$actual_version" != "$expected_version" ]]; then
    echo "Expected $binary to run version $expected_version, got $actual_version" >&2
    exit 1
  fi
}

build_version=$(binary_version "$installed_binary")

latest_tag=
previous_tag=
previous_version=
release_page_number=1
# The build often matches the latest release, so that target would not exercise a switch.
while :; do
  release_page=$(retry gh api "repos/fohte/armyknife/releases?per_page=100&page=$release_page_number")
  release_tags=$(jq -r \
    --arg asset_name "$asset_name" \
    '.[] | select(.draft == false and .prerelease == false and any(.assets[]; .name == $asset_name)) | .tag_name' \
    <<< "$release_page")

  while IFS= read -r release_tag; do
    [[ -n "$release_tag" ]] || continue
    # The newest release with the asset, which lags releases/latest while its build is uploading.
    latest_tag=${latest_tag:-$release_tag}
    release_version=${release_tag#v}
    if ! version_is_less "$release_version" "$build_version"; then
      continue
    fi
    previous_tag=$release_tag
    previous_version=$release_version
    break
  done <<< "$release_tags"
  [[ -n "$previous_tag" ]] && break

  if (($(jq 'length' <<< "$release_page") < 100)); then
    break
  fi
  release_page_number=$((release_page_number + 1))
done
if [[ -z "$previous_tag" ]]; then
  echo "No release older than build version $build_version contains $asset_name" >&2
  exit 1
fi

latest_version=${latest_tag#v}
echo "Using previous release $previous_tag (version $previous_version)"
retry gh release download "$latest_tag" \
  --repo fohte/armyknife \
  --pattern "$asset_name" \
  --clobber \
  --dir "$latest_dir"
tar -xzf "$latest_dir/$asset_name" -C "$latest_dir"
latest_binary="$latest_dir/a"
if [[ ! -x "$latest_binary" ]]; then
  echo "Latest release archive did not contain an executable a binary" >&2
  exit 1
fi

retry gh release download "$previous_tag" \
  --repo fohte/armyknife \
  --pattern "$asset_name" \
  --clobber \
  --dir "$previous_dir"
tar -xzf "$previous_dir/$asset_name" -C "$previous_dir"
previous_binary="$previous_dir/a"
if [[ ! -x "$previous_binary" ]]; then
  echo "Release archive did not contain an executable a binary" >&2
  exit 1
fi
assert_binary_version "$latest_binary" "$latest_version"
assert_binary_version "$previous_binary" "$previous_version"

prepare_update_lookup latest-release
if [[ "$can_run_lookup" == true ]]; then
  echo "Checking latest-release update lookup"
  retry_fetch run_with_timeout 180 "$installed_binary" update
  assert_binary_version "$installed_binary" "$expected_update_version"
  restore_build_binary
fi

last_update_check="$XDG_CACHE_HOME/armyknife/last_update_check"
prepare_update_lookup automatic
if [[ "$can_run_lookup" == true ]]; then
  echo "Checking automatic update lookup"
  # The check time is written before the fetch, so every attempt has to make it due again.
  list_with_due_update_check() {
    printf '0\n' > "$last_update_check"
    run_with_timeout 300 "$installed_binary" agent peer list
  }
  if ! auto_update_output=$(retry_fetch list_with_due_update_check); then
    printf '%s\n' "$auto_update_output" >&2
    exit 1
  fi
  printf '%s\n' "$auto_update_output"
  if [[ "$auto_update_output" == *"Auto-update failed:"* || "$auto_update_output" == *"Auto-update task failed:"* ]]; then
    echo "Automatic update reported a failure" >&2
    exit 1
  fi
  last_update_check_time=$(cat "$last_update_check")
  if [[ ! "$last_update_check_time" =~ ^[0-9]+$ ]] || ((last_update_check_time == 0)); then
    echo "Automatic update did not refresh $last_update_check" >&2
    exit 1
  fi
  assert_binary_version "$installed_binary" "$expected_update_version"
  restore_build_binary
else
  # Without a recent check time, later commands would auto-update the binaries under test.
  date +%s > "$last_update_check"
fi

echo "Downgrading the installed binary to $previous_version"
retry_fetch run_with_timeout 300 "$installed_binary" update --to "$previous_version"
assert_binary_version "$installed_binary" "$previous_version"

kept_build_binary="$HOME/Library/Application Support/armyknife/versions/aarch64-apple-darwin/$build_version/a"
if [[ ! -x "$kept_build_binary" ]]; then
  echo "Expected the build binary to be kept at $kept_build_binary" >&2
  exit 1
fi
if ! cmp -s "$kept_build_binary" "$new_binary"; then
  echo "The kept build binary does not match $new_binary" >&2
  exit 1
fi

echo "Upgrading from $previous_version to the kept build version $build_version"
run_with_timeout 300 "$installed_binary" update --to "$build_version"
assert_binary_version "$installed_binary" "$build_version"
if ! cmp -s "$installed_binary" "$new_binary"; then
  echo "The installed binary does not match the build artifact $new_binary" >&2
  exit 1
fi

session_id=00000000-0000-4000-8000-000000000001
database_path="$XDG_CACHE_HOME/armyknife/cc/sessions/sessions.db"
transcript_path="$e2e_root/session.jsonl"
mkdir -p "$e2e_root"
cat > "$transcript_path" << 'JSONL'
{"type":"user","message":{"role":"user","content":"Inspect the fictional sample report."}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"The fictional sample report is ready."}]}}
JSONL

send_hook() {
  local binary=$1
  local event=$2
  local payload=$3

  printf '%s\n' "$payload" | "$binary" agent hook event "$event"
}

hook_payload() {
  local event=$1

  case "$event" in
    session-start)
      jq -cn \
        --arg session_id "$session_id" \
        --arg cwd "$GITHUB_WORKSPACE" \
        --arg transcript_path "$transcript_path" \
        '{session_id: $session_id, cwd: $cwd, transcript_path: $transcript_path, source: "startup"}'
      ;;
    user-prompt-submit)
      jq -cn \
        --arg session_id "$session_id" \
        --arg cwd "$GITHUB_WORKSPACE" \
        --arg transcript_path "$transcript_path" \
        '{session_id: $session_id, cwd: $cwd, transcript_path: $transcript_path, prompt: "Inspect the fictional sample report."}'
      ;;
    stop)
      jq -cn \
        --arg session_id "$session_id" \
        --arg cwd "$GITHUB_WORKSPACE" \
        --arg transcript_path "$transcript_path" \
        '{session_id: $session_id, cwd: $cwd, transcript_path: $transcript_path, last_assistant_message: "The fictional sample report is ready.", background_tasks: [{id: "fictional-background-task", type: "shell", status: "running"}]}'
      ;;
    *)
      echo "Unknown hook event: $event" >&2
      return 1
      ;;
  esac
}

assert_session_database() {
  if [[ ! -s "$database_path" ]]; then
    echo "Expected session database was not created: $database_path" >&2
    exit 1
  fi
}

assert_session_visible() {
  local binary=$1
  local peer_list

  peer_list=$("$binary" agent peer list)
  if ! jq -e --arg session_id "$session_id" \
    'any(.[]; .session_id == $session_id)' <<< "$peer_list" > /dev/null; then
    echo "Session $session_id was not visible to $binary" >&2
    printf '%s\n' "$peer_list" >&2
    exit 1
  fi
}

echo "Creating state with latest release $latest_tag"
send_hook "$latest_binary" session-start "$(hook_payload session-start)"
send_hook "$latest_binary" user-prompt-submit "$(hook_payload user-prompt-submit)"
assert_session_database

echo "Reading latest-release state with the build binary"
assert_session_visible "$new_binary"

echo "Upgrading state with the current binary"
send_hook "$new_binary" user-prompt-submit "$(hook_payload user-prompt-submit)"
send_hook "$new_binary" stop "$(hook_payload stop)"
assert_session_database
assert_session_visible "$new_binary"

echo "Reading upgraded state with $latest_tag"
assert_session_visible "$latest_binary"

build_major=${build_version%%.*}
bad_version="$((build_major + 1)).0.0"
version_root="$HOME/Library/Application Support/armyknife/versions/aarch64-apple-darwin"
bad_binary="$version_root/$bad_version/a"
rejected_version_file="$version_root/.rejected-version"
failure_marker="$e2e_root/update-guard-self-check-$$"
mkdir -p "$(dirname "$bad_binary")"
cat > "$bad_binary" << EOF
#!/bin/sh
fake_version='$bad_version'
installed_binary='$installed_binary'
failure_marker='$failure_marker'

if [ "\$1" = "--version" ]; then
  printf 'armyknife %s\\n' "\$fake_version"
  exit 0
fi

if [ "\$1" = "doctor" ] && [ "\$2" = "--self-check" ]; then
  if [ "\$0" = "\$installed_binary" ]; then
    attempts=0
    while [ ! -e "\$failure_marker" ] && [ "\$attempts" -lt 30 ]; do
      sleep 1
      attempts=\$((attempts + 1))
    done
    echo 'synthetic post-activation self-check failure' >&2
    exit 1
  fi
  exit 0
fi

exit 1
EOF
chmod +x "$bad_binary"

echo "Checking the saved candidate passes self-check before activation"
run_with_timeout 10 "$bad_binary" doctor --self-check

echo "Activating synthetic broken version $bad_version"
if ! activation_output=$(run_with_timeout 300 "$installed_binary" update --to "$bad_version" 2>&1); then
  printf '%s\n' "$activation_output" >&2
  exit 1
fi
printf '%s\n' "$activation_output"
if [[ "$activation_output" != *"Updated to version $bad_version!"* ]]; then
  echo "The update command did not activate $bad_version" >&2
  exit 1
fi
assert_binary_version "$installed_binary" "$bad_version"
: > "$failure_marker"

echo "Waiting up to 60 seconds for update-guard rollback"
rollback_deadline=$((SECONDS + 60))
while ((SECONDS < rollback_deadline)); do
  current_version=$(binary_version "$installed_binary" 2> /dev/null || true)
  rejected_version=$(cat "$rejected_version_file" 2> /dev/null || true)
  if [[ "$current_version" == "$build_version" && "$rejected_version" == "$bad_version" ]]; then
    break
  fi
  sleep 1
done

assert_binary_version "$installed_binary" "$build_version"
if ! cmp -s "$installed_binary" "$new_binary"; then
  echo "The update guard did not restore the current build binary" >&2
  exit 1
fi
if [[ ! -f "$rejected_version_file" ]] || [[ "$(cat "$rejected_version_file")" != "$bad_version" ]]; then
  echo "The update guard did not reject automatic updates to $bad_version" >&2
  exit 1
fi
