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
previous_dir="$e2e_root/previous"

export HOME="$e2e_root/home"
export XDG_CONFIG_HOME="$e2e_root/config"
export XDG_CACHE_HOME="$e2e_root/cache"

mkdir -p "$HOME" "$XDG_CONFIG_HOME/armyknife" "$XDG_CACHE_HOME/armyknife" "$previous_dir"

# Disable notifications that need a user session or notification service.
cat > "$XDG_CONFIG_HOME/armyknife/e2e.yaml" << 'YAML'
notification:
  enabled: false
YAML

# The command dispatcher checks this marker before most commands and may replace
# the binary under test if the cache is empty or older than 24 hours.
date +%s > "$XDG_CACHE_HOME/armyknife/last_update_check"

# The published binary matters here; rebuilding an older tag can hide packaging differences.
previous_tag=
release_page_number=1
while :; do
  release_page=$(gh api "repos/fohte/armyknife/releases?per_page=100&page=$release_page_number")
  previous_tag=$(jq -r \
    --arg asset_name "$asset_name" \
    '[.[] | select(any(.assets[]; .name == $asset_name)) | .tag_name] | first // empty' \
    <<< "$release_page")
  if [[ -n "$previous_tag" ]]; then
    break
  fi
  if (($(jq 'length' <<< "$release_page") < 100)); then
    break
  fi
  release_page_number=$((release_page_number + 1))
done
if [[ -z "$previous_tag" || "$previous_tag" == "null" ]]; then
  echo "No release contains $asset_name" >&2
  exit 1
fi

echo "Using previous release $previous_tag"
gh release download "$previous_tag" \
  --repo fohte/armyknife \
  --pattern "$asset_name" \
  --dir "$previous_dir"
tar -xzf "$previous_dir/$asset_name" -C "$previous_dir"
previous_binary="$previous_dir/a"
if [[ ! -x "$previous_binary" ]]; then
  echo "Release archive did not contain an executable a binary" >&2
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

  printf '%s\n' "$payload" | "$binary" agent hook "$event"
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

echo "Creating state with $previous_tag"
send_hook "$previous_binary" session-start "$(hook_payload session-start)"
send_hook "$previous_binary" user-prompt-submit "$(hook_payload user-prompt-submit)"
assert_session_database

echo "Reading previous-release state with the current binary"
assert_session_visible "$new_binary"

echo "Upgrading state with the current binary"
send_hook "$new_binary" user-prompt-submit "$(hook_payload user-prompt-submit)"
send_hook "$new_binary" stop "$(hook_payload stop)"
assert_session_database
assert_session_visible "$new_binary"

echo "Reading upgraded state with $previous_tag"
assert_session_visible "$previous_binary"
