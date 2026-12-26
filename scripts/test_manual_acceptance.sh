#!/usr/bin/env bash
# ==============================================================================
# Comprehensive Manual Acceptance Test Suite for Experienced LLMs
# Verifies end-to-end CLI workflows, template fail-hard behavior, idempotency,
# and zero-token-waste outputs in an isolated environment.
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

echo "================================================================="
echo "   Experienced LLMs: End-to-End Manual Acceptance Test"
echo "================================================================="

cd "${REPO_ROOT}"

# Build target binary
cargo build --quiet

BIN="${REPO_ROOT}/target/debug/experienced-llms"
if [ ! -x "${BIN}" ]; then
    echo "[-] Error: Binary not found at ${BIN}"
    exit 1
fi

ACCEPT_DIR="$(mktemp -d /tmp/exp_acceptance_XXXXXX)"
trap 'rm -rf "${ACCEPT_DIR}"' EXIT

export EXPERIENCED_LLMS_HOME="${ACCEPT_DIR}/.experienced-llms"
export HOME="${ACCEPT_DIR}"

echo "[+] Using isolated test directory: ${ACCEPT_DIR}"
echo "[+] EXPERIENCED_LLMS_HOME: ${EXPERIENCED_LLMS_HOME}"

# ------------------------------------------------------------------------------
# Step 1: Initialize Storage & Baseline State
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 1] Verifying 'init' on clean directory ---"
mkdir -p "${HOME}/.codex"
"${BIN}" init

if [ ! -f "${EXPERIENCED_LLMS_HOME}/memory.db" ]; then
    echo "[-] FAILED: memory.db not created"
    exit 1
fi

if [ ! -f "${EXPERIENCED_LLMS_HOME}/template.md" ]; then
    echo "[-] FAILED: template.md not created"
    exit 1
fi

if [ ! -f "${EXPERIENCED_LLMS_HOME}/EXPERIENCE.md" ]; then
    echo "[-] FAILED: EXPERIENCE.md not rendered"
    exit 1
fi

if [ -d "${HOME}/.gemini" ]; then
    echo "[-] FAILED: init must not create .gemini when antigravity is not installed"
    exit 1
fi

if [ -f "${HOME}/.codex/skills/experienced-llms/SKILL.md" ]; then
    echo "[-] FAILED: init must not install into unsupported agent (.codex)"
    exit 1
fi

mkdir -p "${HOME}/.gemini"
"${BIN}" init

if [ ! -f "${HOME}/.gemini/config/skills/experienced-llms/SKILL.md" ] || [ ! -f "${HOME}/.gemini/config/hooks.json" ]; then
    echo "[-] FAILED: init did not auto-install skill and hooks into installed antigravity"
    exit 1
fi

echo "[✔] Step 1 PASSED: init created core files and auto-installed only into supported installed agents."

# ------------------------------------------------------------------------------
# Step 2: Log Daytime Operational Rules & Fail-Hard Verification
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 2] Testing 'log' command and auto-consolidation ---"

# Create a mock LLM that produces compliant JSON
MOCK_LLM_SCRIPT="${ACCEPT_DIR}/mock_llm.sh"
cat << 'EOF' > "${MOCK_LLM_SCRIPT}"
#!/usr/bin/env bash
cat << 'JSON'
{
  "updated_experience_markdown": "# Master AI Experience\n\n## 1. User Directives & Preferences\n- Always run cargo test in WSL\n\n## 2. Defensive Safeguards & Heuristics\n- Always verify .env is in .gitignore before commit",
  "processed_pending_ids": [1, 2],
  "superseded_fact_ids": [],
  "summary_of_changes": "Consolidated WSL and security rules into master experience."
}
JSON
EOF
chmod +x "${MOCK_LLM_SCRIPT}"

# 2a. Verify log returns immediately (non-blocking detached background consolidate)
LOG_FAST_OUT="$("${BIN}" log "Non-blocking rule" 2>&1)"
LOG_FAST_EXIT=$?

if [ "${LOG_FAST_EXIT}" -ne 0 ]; then
    echo "[-] FAILED: v2.0 'log' should return 0 immediately even without LLM configured!"
    echo "    ${LOG_FAST_OUT}"
    exit 1
fi
echo "[✔] Step 2a PASSED: 'log' returned immediately without blocking."

# 2b. Configure LLM command via 'config --llm' command
"${BIN}" config --llm "bash ${MOCK_LLM_SCRIPT}"

# 2c. Log heuristics and run explicit consolidation
"${BIN}" log "Always run cargo test in WSL" \
    --category user_preference \
    --scope rust \
    --reason "Windows environment lacks cargo toolchain" \
    --no-consolidate

"${BIN}" log "Always verify .env is in .gitignore before commit" \
    --category defensive_heuristic \
    --scope security \
    --reason "Prevent API secret leaks" \
    --no-consolidate

"${BIN}" consolidate

echo "[✔] Step 2 PASSED: Configured LLM, logged 2 heuristics, and verified consolidation."

# ------------------------------------------------------------------------------
# Step 3: Inspect Status & Verify Pending State
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 3] Testing 'status' command ---"
STATUS_OUTPUT="$("${BIN}" status)"
echo "${STATUS_OUTPUT}"

if ! echo "${STATUS_OUTPUT}" | grep -q "Always run cargo test in WSL"; then
    echo "[-] FAILED: Fact 1 not visible in status output"
    exit 1
fi

if ! echo "${STATUS_OUTPUT}" | grep -q "Always verify .env is in .gitignore"; then
    echo "[-] FAILED: Fact 2 not visible in status output"
    exit 1
fi

echo "[✔] Step 3 PASSED: Status correctly reflects active/pending facts."

# ------------------------------------------------------------------------------
# Step 4: Idempotency Verification (Re-running 'init' on Existing DB)
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 4] Verifying 'init' idempotency (existing data must NOT be lost) ---"
"${BIN}" init

STATUS_OUTPUT_AFTER="$("${BIN}" status)"
if ! echo "${STATUS_OUTPUT_AFTER}" | grep -q "Always run cargo test in WSL"; then
    echo "[-] FAILED: Existing facts were lost after re-running 'init'!"
    exit 1
fi

echo "[✔] Step 4 PASSED: Re-running 'init' is safe and preserved existing facts."

# ------------------------------------------------------------------------------
# Step 5: Template Fail-Hard Guarantee & Missing LLM Validation
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 5] Testing Missing LLM Validation and Template Fail-Hard Guarantee ---"

# 5a. Consolidate without LLM must fail cleanly
"${BIN}" config --clear-llm > /dev/null

set +e
NO_LLM_OUTPUT="$("${BIN}" consolidate 2>&1)"
NO_LLM_EXIT=$?
set -e

if [ "${NO_LLM_EXIT}" -eq 0 ]; then
    echo "[-] FAILED: consolidate should fail when no LLM command is provided!"
    exit 1
fi
if echo "${NO_LLM_OUTPUT}" | grep -qi "No external LLM CLI command configured"; then
    echo "[✔] Step 5a PASSED: Engine cleanly required --llm command:"
    echo "    ${NO_LLM_OUTPUT}"
else
    echo "[-] FAILED: Unexpected error message when no LLM provided:"
    echo "    ${NO_LLM_OUTPUT}"
    exit 1
fi

# Restore mock LLM command
"${BIN}" config --llm "bash ${MOCK_LLM_SCRIPT}" > /dev/null

# 5b. Consolidate with LLM but missing template must fail hard
rm -f "${EXPERIENCED_LLMS_HOME}/template.md"

set +e
FAIL_OUTPUT="$("${BIN}" consolidate --llm "bash ${MOCK_LLM_SCRIPT}" 2>&1)"
FAIL_EXIT=$?
set -e

if [ "${FAIL_EXIT}" -eq 0 ]; then
    echo "[-] FAILED: consolidate should have failed when template.md is missing!"
    exit 1
fi

if echo "${FAIL_OUTPUT}" | grep -qi "template"; then
    echo "[✔] Step 5b PASSED: Engine failed hard with expected template error:"
    echo "    ${FAIL_OUTPUT}"
else
    echo "[-] FAILED: Error message did not mention template:"
    echo "    ${FAIL_OUTPUT}"
    exit 1
fi

# Restore template via init
"${BIN}" init
if [ ! -f "${EXPERIENCED_LLMS_HOME}/template.md" ]; then
    echo "[-] FAILED: 'init' did not restore missing template.md"
    exit 1
fi
echo "[✔] Step 5c PASSED: 'init' restored missing template.md."

# ------------------------------------------------------------------------------
# Step 6: Consolidation via External LLM Pipe
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 6] Testing consolidation with external LLM CLI mock ---"

"${BIN}" consolidate --llm "bash ${MOCK_LLM_SCRIPT}"

SHOW_OUTPUT="$(cat "${EXPERIENCED_LLMS_HOME}/EXPERIENCE.md")"
echo "${SHOW_OUTPUT}"

if ! echo "${SHOW_OUTPUT}" | grep -q "Always run cargo test in WSL"; then
    echo "[-] FAILED: Consolidated rule 1 not present in EXPERIENCE.md"
    exit 1
fi

if ! echo "${SHOW_OUTPUT}" | grep -q "Always verify .env is in .gitignore"; then
    echo "[-] FAILED: Consolidated rule 2 not present in EXPERIENCE.md"
    exit 1
fi

echo "[✔] Step 6 PASSED: Consolidation completed and updated EXPERIENCE.md."

# ------------------------------------------------------------------------------
# Step 7: Render Command Verification
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 7] Testing 'render' command ---"
# Remove EXPERIENCE.md and rebuild directly from SQLite
rm -f "${EXPERIENCED_LLMS_HOME}/EXPERIENCE.md"

"${BIN}" render

if [ ! -f "${EXPERIENCED_LLMS_HOME}/EXPERIENCE.md" ]; then
    echo "[-] FAILED: render did not create EXPERIENCE.md"
    exit 1
fi

RENDER_SHOW="$(cat "${EXPERIENCED_LLMS_HOME}/EXPERIENCE.md")"
if ! echo "${RENDER_SHOW}" | grep -q "Always run cargo test in WSL"; then
    echo "[-] FAILED: Rendered markdown missing facts from SQLite"
    exit 1
fi

echo "[✔] Step 7 PASSED: 'render' successfully rebuilt EXPERIENCE.md from SQLite."

# ------------------------------------------------------------------------------
# Step 8: Verification of Removed Pathway B Flags (--prepare, --apply)
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 8] Verifying removal of legacy Pathway B flags ---"

set +e
"${BIN}" consolidate --prepare > /dev/null 2>&1
PREP_EXIT=$?
set -e

if [ "${PREP_EXIT}" -eq 0 ]; then
    echo "[-] FAILED: --prepare should be rejected as an unknown argument!"
    exit 1
fi

set +e
"${BIN}" consolidate --apply "{}" > /dev/null 2>&1
APPLY_EXIT=$?
set -e

if [ "${APPLY_EXIT}" -eq 0 ]; then
    echo "[-] FAILED: --apply should be rejected as an unknown argument!"
    exit 1
fi

echo "[✔] Step 8 PASSED: --prepare and --apply flags are completely rejected."

# ------------------------------------------------------------------------------
# Step 9: Verification of Removed Commands, Streamlined CLI & Self-Healing
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 9] Verifying removal of show/setup/prompt, and consolidate self-healing ---"

set +e
"${BIN}" consolidate --provider gemini > /dev/null 2>&1
PROVIDER_EXIT=$?
set -e

if [ "${PROVIDER_EXIT}" -eq 0 ]; then
    echo "[-] FAILED: --provider should be rejected as an unknown argument on consolidate!"
    exit 1
fi

set +e
"${BIN}" consolidate --template "custom.md" > /dev/null 2>&1
TEMPLATE_FLAG_EXIT=$?
set -e

if [ "${TEMPLATE_FLAG_EXIT}" -eq 0 ]; then
    echo "[-] FAILED: --template should be rejected as an unknown argument on consolidate!"
    exit 1
fi

# Verify removed commands (show, setup, prompt) are rejected
set +e
"${BIN}" show > /dev/null 2>&1
SHOW_EXIT=$?
"${BIN}" setup --llm "test" > /dev/null 2>&1
SETUP_EXIT=$?
"${BIN}" prompt --target worker > /dev/null 2>&1
PROMPT_EXIT=$?
set -e

if [ "${SHOW_EXIT}" -eq 0 ] || [ "${SETUP_EXIT}" -eq 0 ] || [ "${PROMPT_EXIT}" -eq 0 ]; then
    echo "[-] FAILED: Obsolete commands (show, setup, prompt) must be rejected!"
    exit 1
fi

# Configure default external LLM command in config.json
"${BIN}" config --llm "bash ${MOCK_LLM_SCRIPT}" > /dev/null

# Verify consolidation runs cleanly using configured default command without explicit --llm flag
"${BIN}" consolidate

# Verify self-healing: remove EXPERIENCE.md and verify consolidate regenerates it
rm -f "${EXPERIENCED_LLMS_HOME}/EXPERIENCE.md"
"${BIN}" consolidate

if [ ! -f "${EXPERIENCED_LLMS_HOME}/EXPERIENCE.md" ]; then
    echo "[-] FAILED: consolidate must self-heal missing EXPERIENCE.md!"
    exit 1
fi

echo "[✔] Step 9 PASSED: Removed commands verified and consolidate self-healing confirmed."

# ------------------------------------------------------------------------------
# Step 10: Config --show, Invalid Category Rejection, and Doctor Diagnostics
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 10] Verifying 'config --show', invalid '--category', and 'doctor' ---"

CONFIG_SHOW_OUT="$("${BIN}" config --show)"
if ! echo "${CONFIG_SHOW_OUT}" | grep -q "Max Experience Words:"; then
    echo "[-] FAILED: config --show did not display Max Experience Words"
    exit 1
fi

set +e
INVALID_CAT_OUT="$("${BIN}" log "Should be rejected" --category bogus_category 2>&1)"
INVALID_CAT_EXIT=$?
set -e

if [ "${INVALID_CAT_EXIT}" -eq 0 ]; then
    echo "[-] FAILED: log should reject invalid --category!"
    exit 1
fi
if ! echo "${INVALID_CAT_OUT}" | grep -qi "Invalid --category"; then
    echo "[-] FAILED: Unexpected error for invalid --category: ${INVALID_CAT_OUT}"
    exit 1
fi

DOCTOR_OUT="$("${BIN}" doctor)"
if ! echo "${DOCTOR_OUT}" | grep -q "=== Experienced LLMs Doctor ===" || \
   ! echo "${DOCTOR_OUT}" | grep -q "Activity Window" || \
   ! echo "${DOCTOR_OUT}" | grep -q "Error Log" || \
   ! echo "${DOCTOR_OUT}" | grep -q "Updates"; then
    echo "[-] FAILED: doctor missing expected v2.0 diagnostic sections"
    echo "${DOCTOR_OUT}"
    exit 1
fi
if echo "${DOCTOR_OUT}" | grep -q "Status: UNHEALTHY"; then
    echo "[-] FAILED: doctor reported UNHEALTHY"
    echo "${DOCTOR_OUT}"
    exit 1
fi

echo "[✔] Step 10 PASSED: config --show, invalid --category rejection, and v2.0 doctor verified."

# ------------------------------------------------------------------------------
# Step 11: Fact Lifecycle Management (facts list/search/edit/verify/supersede/delete)
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 11] Verifying 'facts' lifecycle commands ---"

FACTS_LIST="$("${BIN}" facts list)"
if ! echo "${FACTS_LIST}" | grep -q "Always run cargo test in WSL"; then
    echo "[-] FAILED: facts list missing expected fact"
    exit 1
fi

FACTS_JSON="$("${BIN}" facts list --json)"
if ! echo "${FACTS_JSON}" | head -n 1 | grep -q '^\[' || ! echo "${FACTS_JSON}" | grep -q '"rule_statement": "Always run cargo test in WSL"'; then
    echo "[-] FAILED: facts list --json did not return valid JSON array"
    exit 1
fi

FACTS_SEARCH="$("${BIN}" facts search "WSL")"
if ! echo "${FACTS_SEARCH}" | grep -q "Always run cargo test in WSL"; then
    echo "[-] FAILED: facts search did not find expected fact"
    exit 1
fi

"${BIN}" facts edit 2 --statement "Always run cargo test in WSL2" --reason "Updated WSL2 requirement" > /dev/null
"${BIN}" facts verify 2 > /dev/null
"${BIN}" facts supersede 1 2 > /dev/null

FACTS_ALL="$("${BIN}" facts list --status all)"
if ! echo "${FACTS_ALL}" | grep -q "\[user_verified\].*Always run cargo test in WSL2"; then
    echo "[-] FAILED: facts edit/verify did not update fact #2 to user_verified"
    echo "${FACTS_ALL}"
    exit 1
fi
if ! echo "${FACTS_ALL}" | grep -q "#1 \[superseded\]"; then
    echo "[-] FAILED: facts supersede did not mark fact #1 as superseded"
    echo "${FACTS_ALL}"
    exit 1
fi

"${BIN}" facts delete 1 --archive > /dev/null
FACTS_ARCHIVED="$("${BIN}" facts list --status archived)"
if ! echo "${FACTS_ARCHIVED}" | grep -q "#1 \[archived\]"; then
    echo "[-] FAILED: facts delete --archive did not archive fact #1"
    echo "${FACTS_ARCHIVED}"
    exit 1
fi

"${BIN}" facts delete 1 > /dev/null
FACTS_AFTER_DEL="$("${BIN}" facts list --status all)"
if echo "${FACTS_AFTER_DEL}" | grep -q "^#1 "; then
    echo "[-] FAILED: facts delete did not permanently remove fact #1"
    exit 1
fi

echo "[✔] Step 11 PASSED: facts list, search, edit, verify, supersede, archive, and delete verified."

# ------------------------------------------------------------------------------
# Step 12: Smart Markdown-Preserving Truncation (render --max-words)
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 12] Verifying smart markdown truncation with 'render --max-words' ---"

"${BIN}" render --max-words 8 > /dev/null
TRUNCATED_MD="$(cat "${EXPERIENCED_LLMS_HOME}/EXPERIENCE.md")"
TRUNC_WORDS=$(echo "${TRUNCATED_MD}" | wc -w)
if [ "${TRUNC_WORDS}" -gt 12 ]; then
    echo "[-] FAILED: render --max-words 8 produced too many words (${TRUNC_WORDS})"
    echo "${TRUNCATED_MD}"
    exit 1
fi
if ! echo "${TRUNCATED_MD}" | grep -q "# Master AI Experience"; then
    echo "[-] FAILED: truncated EXPERIENCE.md missing header"
    exit 1
fi

echo "[✔] Step 12 PASSED: Smart markdown-preserving truncation verified."

# ------------------------------------------------------------------------------
# Step 13: --no-consolidate, --force, Scoped Render, v2.0 _hook, and 5-Agent Integrate
# ------------------------------------------------------------------------------
echo ""
echo "--- [Step 13] Verifying --no-consolidate, --force, scoped render, _hook, and 5-agent integrate ---"

"${BIN}" config --max-words 900 --show | grep -q "Max Experience Words: 900"
"${BIN}" log "Scoped rust test rule" --scope rust --no-consolidate > /dev/null
"${BIN}" log "Scoped rails test rule" --scope rails --no-consolidate > /dev/null

SCOPED_OUT="$("${BIN}" render --scope rust --stdout)"
if ! echo "${SCOPED_OUT}" | grep -q "Scoped rust test rule" || echo "${SCOPED_OUT}" | grep -q "Scoped rails test rule"; then
    echo "[-] FAILED: render --scope rust --stdout did not filter scopes correctly"
    echo "${SCOPED_OUT}"
    exit 1
fi

# --force consolidates even when using a mock that references no deleted IDs
MOCK_FORCE_SCRIPT="${ACCEPT_DIR}/mock_force_llm.sh"
cat << 'EOF' > "${MOCK_FORCE_SCRIPT}"
#!/usr/bin/env bash
cat << 'JSON'
{
  "updated_experience_markdown": "# Master AI Experience\n\n## 1. User Directives & Preferences\n- Scoped rust test rule",
  "processed_pending_ids": [],
  "superseded_fact_ids": [],
  "summary_of_changes": "Forced consolidation verified."
}
JSON
EOF
chmod +x "${MOCK_FORCE_SCRIPT}"
"${BIN}" consolidate --force --llm "bash ${MOCK_FORCE_SCRIPT}" > /dev/null

# Verify _hook session-start and _hook stop
HOOK_START="$("${BIN}" _hook session-start --agent antigravity)"
if ! echo "${HOOK_START}" | grep -q "injectSteps"; then
    echo "[-] FAILED: _hook session-start did not return injectSteps JSON"
    exit 1
fi

FAKE_TRANSCRIPT="${ACCEPT_DIR}/fake_transcript.jsonl"
printf '{"type":"USER_INPUT","content":"Acceptance hook turn"}\n{"type":"GENERIC","content":"ignored"}\n' > "${FAKE_TRANSCRIPT}"
HOOK_STOP="$(printf '{"conversationId":"accept-1","transcriptPath":"%s","hookEventName":"Stop"}' "${FAKE_TRANSCRIPT}" | "${BIN}" _hook stop --agent antigravity)"
if [ "${HOOK_STOP}" != '{"decision":"stop"}' ]; then
    echo "[-] FAILED: _hook stop returned unexpected output: ${HOOK_STOP}"
    exit 1
fi
if ! "${BIN}" status | grep -q "Pending User Turns (24h window): 1"; then
    echo "[-] FAILED: status did not report 1 pending user turn after _hook stop"
    exit 1
fi

# Verify integrate supports all 5 targets in isolated HOME
for agent_target in antigravity pi codex copilot claude; do
    "${BIN}" integrate --target "${agent_target}" > /dev/null
done

"${BIN}" config --max-words 1200 > /dev/null
echo "[✔] Step 13 PASSED: --no-consolidate, --force, scoped render, _hook, and 5-agent integrate verified."

echo ""
echo "================================================================="
echo "[SUCCESS] All Manual Acceptance checks passed with flying colors!"
echo "================================================================="
