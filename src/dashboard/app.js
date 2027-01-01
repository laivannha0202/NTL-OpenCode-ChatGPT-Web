// ntl dashboard. Every piece of text from the server goes in through textContent; nothing is parsed as HTML.
"use strict"

const $ = (id) => document.getElementById(id)
let csrf = ""
let profile = ""
let unlocked = 0
let shown = 0

function h(tag, attrs, ...children) {
  const node = document.createElement(tag)
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value === false || value === null || value === undefined) continue
    if (key.startsWith("on")) node.addEventListener(key.slice(2), value)
    else if (key === "class") node.className = value
    else if (key in node && typeof value !== "string") node[key] = value
    else node.setAttribute(key, value)
  }
  node.append(...children.flat(3).filter((c) => c !== null && c !== undefined && c !== false).map((c) => (c instanceof Node ? c : String(c))))
  return node
}

async function api(path, body) {
  const headers = { "X-NTL-CSRF": csrf }
  const options = body === undefined ? { headers } : { method: "POST", headers: { ...headers, "Content-Type": "application/json" }, body: JSON.stringify(body) }
  const response = await fetch(path, { cache: "no-store", signal: AbortSignal.timeout(200000), ...options })
  const data = await response.json()
  if (response.status === 401 && csrf) expired(data.message)
  return { status: response.status, data }
}

// ------------------------------------------------------------ words

const STATUS = { CREATED: "mới tạo", CONTEXT_READY: "đã chuẩn bị", WAITING_USER: "chờ bạn", RUNNING: "đang chạy", TESTING: "đang test", NEEDS_APPROVAL: "chờ duyệt", PAUSED: "tạm dừng", DONE: "xong", FAILED: "hỏng", BLOCKED: "bị chặn" }
const TONE = { DONE: "good", passed: "good", PASS: "good", FAILED: "bad", BLOCKED: "bad", failed: "bad", timeout: "bad", FAIL: "bad", cancelled: "warn", NEEDS_APPROVAL: "warn", WAITING_USER: "warn" }

const when = (at) => (at ? new Date(at * 1000).toLocaleString("vi-VN") : "chưa có")
const span = (s) => (s === null || s === undefined ? "?" : s >= 3600 ? `${Math.floor(s / 3600)} giờ ${Math.floor((s % 3600) / 60)} phút` : s >= 60 ? `${Math.floor(s / 60)} phút` : `${s} giây`)
const folder = (path) => String(path || "").split("/").filter(Boolean).pop() || String(path || "")
const badge = (text, tone) => h("span", { class: `badge ${tone || TONE[text] || ""}` }, STATUS[text] || text)
const yes = (value, on = "có", off = "không") => badge(value ? on : off, value ? "good" : "")
const leaseFacts = (d) => [
  ["Phiên đang thuê", d?.sessions],
  ["Số thẻ đã xác minh sở hữu", d?.owned_tabs],
  ["Quyền quản lý", d?.ownership],
  ["Dọn sau khi rảnh", d?.cleanup_after_s == null ? "chưa xác định" : span(d.cleanup_after_s)],
  ["Dự kiến dọn", d?.cleanup],
]
const code = (text) => h("code", {}, text)
const link = (url, text) => h("a", { href: url, target: "_blank", rel: "noreferrer noopener" }, text || url)
const empty = (text) => h("p", { class: "empty" }, text)
const card = (title, ...body) => h("section", { class: "card" }, title ? h("h2", {}, title) : null, body)
const facts = (pairs) => h("dl", {}, pairs.filter(Boolean).map(([k, v]) => [h("dt", {}, k), h("dd", {}, v ?? "chưa có")]))
const failure = (data) => h("p", { class: "error" }, `Lỗi [${data.error}]: ${data.message}`)

/** A table that turns into one block per row on a narrow screen. */
function table(heads, rows, none) {
  if (!rows.length) return empty(none)
  return h("table", {}, h("thead", {}, h("tr", {}, heads.map((t) => h("th", { scope: "col" }, t)))),
    h("tbody", {}, rows.map((cells) => h("tr", {}, cells.map((c, i) => h("td", { "data-label": heads[i] }, h("div", {}, c)))))))
}

// ------------------------------------------------------------ changing things

function confirmed(title, text) {
  const dialog = $("confirm")
  $("confirm-title").textContent = title
  $("confirm-text").textContent = text
  dialog.returnValue = ""
  dialog.showModal()
  $("confirm-no").focus()
  return new Promise((done) => dialog.addEventListener("close", () => done(dialog.returnValue === "yes"), { once: true }))
}

function say(tone, title, lines) {
  $("result").replaceChildren(h("div", { class: `notice ${tone}` }, h("strong", {}, title), lines.map((l) => h("div", {}, l)),
    h("button", { type: "button", class: "quiet", onclick: () => $("result").replaceChildren() }, "Đóng")))
}

const WORDS = { done: "xong", requested: "đã yêu cầu", not_running: "không còn chạy", task_id: "task", running: "đang chạy", ready: "sẵn sàng", started: "vừa mở", closed: "đã đóng", stopped: "đã dừng", configured: "đã cài đặt", stalled: "bị treo", approved: "đã duyệt", cancel: "hủy", status: "trạng thái", enabled: "bật", state: "trạng thái", taken: "đã đưa vào", files: "tệp", tunnels_stopped: "tunnel đã dừng ở hồ sơ", cancelled: "task đã hủy", errors: "lỗi", next: "bước tiếp", note: "ghi chú", label: "tên", active: "đang dùng", previous: "hồ sơ trước", busy: "task đang chạy", tunnel_stopped: "tunnel đã dừng", disabled: "đã tắt" }

function words(result) {
  return Object.entries(result || {}).filter(([, v]) => v !== null && !(Array.isArray(v) && !v.length)).map(([k, v]) => {
    const value = v === true ? "có" : v === false ? "không" : Array.isArray(v) ? v.join(", ") : STATUS[v] || (k === "cancel" && WORDS[v]) || v
    return `${WORDS[k] || k}: ${value}`
  })
}

async function act(name, params, title, button) {
  if (!unlocked) {
    say("warn", "Trang đang ở chế độ chỉ đọc", ["Bật công tắc “Cho phép thay đổi” ở đầu trang rồi làm lại."])
    $("unlock").focus()
    return
  }
  if (button) button.classList.add("working")
  say("", `${title}: đang chạy…`, [])
  try {
    const { data } = await api("/api/action", { action: name, ...params })
    if (!csrf) return
    if (data.ok && name === "profile.use" && data.result.active !== profile) {
      expired(`Đã chuyển sang hồ sơ ${data.result.active}. Tải lại trang và xác nhận phiên mới.`)
      return
    }
    if (data.ok) say(data.result?.errors?.length ? "bad" : "good", `${title}: xong`, words(data.result))
    else say("bad", `${title}: không được`, [`Lỗi [${data.error}]: ${data.message}`])
  } catch {
    say("bad", `${title}: không rõ kết quả`, ["Mất kết nối giữa chừng. Kiểm tra lại trạng thái trước khi làm lại."])
  }
  await render()
}

/** A button that changes something. It stays reachable while read-only, and then says how to unlock. */
function change(text, name, params, options = {}) {
  const button = h("button", { type: "button", class: `change ${options.class || ""}`, "aria-disabled": String(!unlocked), "data-action": name }, text)
  button.addEventListener("click", async () => {
    if (unlocked && options.confirm && !(await confirmed(text, options.confirm))) return
    act(name, typeof params === "function" ? params() : params, text, button)
  })
  return button
}

// ------------------------------------------------------------ pages

const taskLink = (t) => h("a", { href: `#/sessions/${t.task_id}` }, t.task_id.slice(0, 8))
const testBadges = (tests) => (tests.length ? tests.map((t) => badge(`${t.id}: ${t.outcome}`, TONE[t.outcome])) : "chưa chạy")

const taskTable = (tasks, none) => table(["Task", "Dự án", "Trạng thái", "Test", "Tạo lúc"],
  tasks.map((t) => [taskLink(t), h("span", { title: t.root }, folder(t.root)), [badge(t.status), t.waiting_approval ? badge("có bản vá chờ duyệt", "warn") : null], testBadges(t.tests), when(t.created_at)]), none)

function tile(label, value, tone, href) {
  return h("a", { class: `tile ${tone || ""}`, href }, h("span", { class: "muted" }, label), h("strong", {}, value))
}

function workspacePicker(projects, selected, onpick) {
  return h("label", { class: "field" }, "Dự án", h("select", { onchange: (e) => onpick(e.target.value) },
    h("option", { value: "" }, "Không chọn"),
    projects.map((p) => h("option", { value: p.workspace_id, selected: p.workspace_id === selected }, p.root))))
}

let skillProject = ""

const PAGES = {
  overview: ["Tổng quan", "overview", (d) => [
    h("div", { class: "tiles" },
      tile("Tunnel", d.tunnel.ready ? "sẵn sàng" : d.tunnel.running ? "chưa sẵn sàng" : d.tunnel.configured ? "đang tắt" : "chưa cài", d.tunnel.ready ? "good" : "", "#/tunnel"),
      tile("Cửa sổ ChatGPT", d.browser.running ? "đang mở" : "đóng", d.browser.running ? "good" : "", "#/browser"),
      tile("Đoạn chat có thẻ", d.chats_open, "", "#/sessions"),
      tile("Task đang chạy", d.tasks_active, "", "#/harness"),
      tile("Chờ bạn duyệt", d.tasks_waiting_approval, d.tasks_waiting_approval ? "warn" : "", "#/sessions"),
      tile("Dự án tin cậy", d.projects, "", "#/projects")),
    card("Bước tiếp theo", h("p", {}, d.browser.next),
      facts([["Chi phí suy luận", d.cost === "UNKNOWN" ? "không có bằng chứng về hóa đơn" : d.cost]])),
    card("Task gần đây", taskTable(d.recent, "Chưa có task nào. Mở OpenCode trong một dự án bằng ntl open --web rồi gõ yêu cầu.")),
  ]],

  profiles: ["Hồ sơ", "profiles", (d) => {
    const cancel = h("input", { type: "checkbox" })
    const name = h("input", { type: "text", maxlength: "40", placeholder: "Tên hồ sơ mới", "aria-label": "Tên hồ sơ mới" })
    return [
      card("Hồ sơ tài khoản", d.note ? h("p", { class: "muted" }, d.note) : null,
        table(["Tên", "Đăng nhập", "Tunnel", "Dự án / phiên", "Thao tác"], d.profiles.map((p) => [
          [h("strong", {}, p.label), " ", code(p.id), p.active ? badge("đang dùng", "good") : null, p.disabled ? badge("đã tắt", "warn") : null],
          { USER_CONFIRMED: "bạn đã xác nhận", LOGIN_REQUIRED: "cần đăng nhập" }[p.login] || "chưa rõ",
          p.tunnel_running ? "đang chạy" : p.tunnel_configured ? "đang tắt" : "chưa cài",
          `${p.projects} / ${p.sessions}${p.busy ? " (đang bận)" : ""}`,
          h("div", { class: "actions" },
            p.active || p.disabled ? null : change("Dùng", "profile.use", () => ({ profile: p.id, cancel_running: cancel.checked })),
            p.active || p.disabled ? null : change("Tắt", "profile.disable", { profile: p.id }, { confirm: `Tắt hồ sơ “${p.label}”? Dữ liệu vẫn được giữ.` }),
            p.disabled ? change("Bật lại", "profile.enable", { profile: p.id }) : null),
        ]), "Chưa có hồ sơ nào."),
        h("label", { class: "check" }, cancel, "Khi đổi hồ sơ, hủy luôn các task đang chạy")),
      card("Thêm hồ sơ", h("div", { class: "actions" }, name, change("Thêm hồ sơ", "profile.add", () => ({ label: name.value })))),
    ]
  }],

  browser: ["Trình duyệt", "browser", (d) => [
    card("Cửa sổ ChatGPT của ntl", facts([
      ["Cửa sổ", yes(d.running, "đang mở", "đóng")],
      ["Đăng nhập (bạn xác nhận)", { USER_CONFIRMED: "đã đăng nhập", LOGIN_REQUIRED: "chưa đăng nhập" }[d.login] || "chưa rõ"],
      ["Loại tài khoản", d.account || "chưa ghi"],
      ["Custom MCP (bạn xác nhận)", d.custom_mcp || "chưa xem"],
      ["Xác nhận plugin lúc", when(d.custom_mcp_at)],
      ["Màn hình", d.screen_lock === "LOCKED" ? badge("đang khóa", "warn") : "chưa xác định"],
      ["Số lần mở", d.launches],
      ...leaseFacts(d.lease),
    ]), h("div", { class: "actions" },
      change("Mở cửa sổ", "browser.open", {}), change("Mở trang Plugins", "browser.plugins", {}), change("Đóng cửa sổ", "browser.close", {}))),
    card("Việc chỉ bạn làm được", h("p", {}, d.next),
      h("p", {}, "Đăng nhập và thêm plugin ở trang chính thức: ", link("https://chatgpt.com/plugins"), ". ntl không đọc trang và không đăng nhập hộ.")),
  ]],

  keys: ["Khóa", "keys", (d) => [
    card("Runtime key của tunnel", facts([["Trạng thái", yes(d.configured, "đã lưu trên máy này", "chưa có")],
      ["Nơi lưu", { keyring: "Secret Service", file: "tệp riêng 0600" }[d.key_store]]]),
      h("p", {}, "Khóa chỉ được nhập trong terminal của bạn, không bao giờ trong trang này. Chạy:"),
      h("pre", {}, "ntl tunnel setup <tunnel_id>"),
      h("p", {}, "Tạo tunnel: ", link("https://platform.openai.com/settings/organization/tunnels"), ". Tạo khóa loại Restricted, chỉ Tunnels Read + Use: ",
        link("https://platform.openai.com/settings/organization/api-keys"), "."),
      h("p", {}, "Xóa khóa khỏi máy: ", code("ntl tunnel forget"), ". Khóa và tunnel trên Platform do bạn tự xóa."),
      d.configured ? change("Xóa khóa trên máy", "tunnel.forget", {}, { confirm: "Ngắt tunnel và xóa tham chiếu khóa của hồ sơ đang xem? Không thu hồi khóa trên Platform." }) : null),
  ]],

  tunnel: ["Tunnel", "tunnel", (d) => [
    card("Đường từ ChatGPT tới máy này", facts([
      ["Cài đặt", yes(d.configured, "đã cài", "chưa cài")],
      ["tunnel-client", yes(d.running, "đang chạy", "đang tắt")],
      ["Còn sống", yes(d.live)],
      ["Sẵn sàng", yes(d.ready)],
      ["Bị treo", d.stalled ? badge("có", "bad") : "không"],
      ["OpenAI trả lời lần cuối", when(d.polled_at)],
      ["Mã HTTP đã nhận", d.openai_answers?.length ? d.openai_answers.join(", ") : "chưa có"],
      ...leaseFacts(d.lease),
    ]), d.configured
      ? h("div", { class: "actions" }, change("Bật tunnel", "tunnel.start", {}), change("Tắt tunnel", "tunnel.stop", {}))
      : h("p", {}, "Chưa cài tunnel. Xem trang ", h("a", { href: "#/keys" }, "Khóa"), " để cài.")),
  ]],

  mcp: ["MCP", "mcp", (d) => {
    let chosen = d.projects[0]?.workspace_id || ""
    const answer = h("span", { id: "selftest" }, "chưa thử")
    const test = h("button", { type: "button", onclick: async () => {
      answer.textContent = "đang thử…"
      const { data } = await api(`/api/page/mcp-test?workspace=${chosen}`)
      answer.replaceChildren(data.error ? failure(data) : h("span", {}, badge(data.result), " ", data.detail))
    } }, "Tự thử")
    return [
      card("Bốn câu hỏi khác nhau", facts([
        ["1. Đã kết nối", [yes(d.connected, "OpenAI đang trả lời tunnel", "chưa")]],
        ["2. Sẵn sàng", yes(d.ready, "tunnel-client sẵn sàng", "chưa")],
        ["3. tools/list (máy tự thử)", d.projects.length
          ? h("div", { class: "actions" }, workspacePicker(d.projects, chosen, (v) => { chosen = v }), test, answer)
          : "cần ít nhất một dự án tin cậy"],
        ["4. Ping cuối", d.last_ping_at ? [when(d.last_ping_at), d.last_ping_mock ? badge("MOCK, không phải ChatGPT", "warn") : null] : "chưa có ping nào trong thế hệ này"],
        ["Quyền của lần ping hết hạn", when(d.last_ping_expires_at)],
      ]), h("p", { class: "muted" }, "Tự thử chỉ chứng minh máy này nói đúng giao thức, không chứng minh ChatGPT đã gọi.")),
      card("Quyền ghi theo dự án", table(["Dự án", "Bản vá qua MCP", "Đường dẫn tự duyệt", "Test chuẩn"], d.projects.map((p) => [
        p.root, p.write_policy === "auto" ? badge("tự áp dụng trong worktree", "warn") : badge("chờ bạn duyệt", "good"),
        p.write_policy === "auto" ? p.auto_paths.join(", ") || "cả worktree" : "không", p.protect_tests ? "được bảo vệ" : "cho sửa",
      ]), "Chưa có dự án. Chạy ntl init trong dự án của bạn.")),
    ]
  }],

  models: ["Models", "models", (d) => [
    card("Chế độ ChatGPT", table(["Chế độ", "Trong /models", "Chế độ đã thấy", "Ai xác nhận", "Hết hạn", "Còn thiếu / bước tiếp"], d.modes.map((m) => [
      h("strong", {}, m.mode), yes(m.in_models),
      m.mode_seen ? `${m.mode_seen}, ${when(m.mode_seen_at)}` : "chưa",
      [m.mode_seen_by === "user_observed" ? "bạn tự thấy" : "chưa ai", m.mode_evidence ? badge(m.mode_evidence) : null],
      m.mode_expires_at ? when(m.mode_expires_at) : "không",
      [m.missing ? h("div", {}, m.missing) : null, code(m.next)],
    ]), "Không có chế độ nào."),
    h("p", { class: "muted" }, "Xác nhận cục bộ không xác thực model phía máy chủ hay chế độ của tin khác. Xem bằng chứng từng lượt ở trang Phiên. Sau một lượt thật, có thể xác nhận trong terminal: "),
    h("pre", {}, "ntl modes --trial auto --saw auto")),
  ]],

  projects: ["Dự án", "projects", (d) => [
    d.projects.length ? d.projects.map((p) => card(folder(p.root), facts([
      ["Đường dẫn", code(p.root)],
      ["Ghi qua MCP", p.write_policy === "auto" ? badge("tự áp dụng", "warn") : badge("chờ duyệt", "good")],
      ["Đường dẫn tự duyệt", p.auto_paths.join(", ") || (p.write_policy === "auto" ? "cả worktree" : "không")],
      ["Cấm sửa", p.protected.join(", ") || "không thêm"],
      ["Test chuẩn", p.protect_tests ? "được bảo vệ" : "cho sửa"],
      ["Số vòng tối đa", p.max_rounds],
    ]), table(["Test", "Lệnh", "Thời hạn"], p.tests.map((t) => [t.id, code(t.command), `${t.timeout_s} giây`]), "Chưa khai báo test nào."),
      p.shared ? change("Thu hồi chia sẻ", "project.revoke", { workspace: p.workspace_id },
        { confirm: `Thu hồi quyền Web và hủy lượt đang chờ của dự án ${folder(p.root)} trong hồ sơ này?` }) : null))
      : empty("Chưa có dự án tin cậy."),
    card("Đổi quyền hoặc test", h("p", {}, "Quyền tin cậy chỉ đổi trong terminal, tại thư mục dự án:"), h("pre", {}, "ntl init --test 'unit=python3 -m unittest' --write ask")),
  ]],

  sessions: ["Phiên", "sessions", (d) => [
    card("Task", taskTable(d.tasks, "Chưa có task nào.")),
    card("Đoạn chat đã ghép", table(["Chế độ yêu cầu / route", "Bằng chứng của lượt", "Phiên", "Thẻ", "Lượt", "Thấy lần cuối", "Ghi chú"], d.relay.map((r) => {
      const e = r.mode_evidence
      return [
        `${e.requested_mode ?? r.mode} / ${e.route_mode ?? r.mode}`,
        facts([
          ["Nguồn", badge(e.mode_source || "UNKNOWN")],
          ["Chế độ đã thấy", e.observed_mode],
          ["Quan sát lúc", when(e.observation_time)],
          ["Lúc gửi", e.state_at_dispatch],
          ["Đường gửi", e.send_path],
          ["Giao lượt", e.delivery_state],
          ["Model máy chủ", e.backend_identity || "không rõ"],
          ["Thế hệ liên kết", e.link_generation],
          ["Hết hạn xác nhận cục bộ", when(e.expires_at ?? r.mode_facts.expires_at)],
          ["Hạn của lượt", when(r.deadline)],
        ]),
        code(r.session), yes(r.card === "open", "đang mở", "đóng"), r.turn || "rảnh", when(r.card_seen_at),
        [typeof r.waits_for === "number" ? badge(`xếp hàng sau ${r.waits_for}`, "warn") : null, r.mock ? badge("MOCK", "warn") : null, r.remote ? badge("chưa rõ ChatGPT đã dừng chưa", "warn") : null, r.chat_saved ? "đã lưu liên kết" : null],
      ]
    }), "Chưa có đoạn chat nào được ghép.")),
  ]],

  task: ["Chi tiết task", null, (d) => [
    card(`Task ${d.task_id}`, facts([
      ["Dự án", code(d.root)], ["Trạng thái", badge(d.status)], ["Lý do", d.reason || "không"], ["Kênh", d.channel],
      ["Chế độ yêu cầu / xác nhận", `${d.requested_mode} / ${d.confirmed_mode}`], ["Vòng", `${d.round}/${d.max_rounds}`], ["Test", testBadges(d.tests)],
      d.patch_in ? ["Bản vá đang ở", d.patch_in === "MAIN_TREE" ? badge("repo của bạn", "good") : "worktree riêng"] : null,
    ]), h("div", { class: "actions" },
      d.active ? change("Hủy task", "task.cancel", { workspace: d.workspace_id, task: d.task_id }, { confirm: "Hủy task này? Test đang chạy sẽ dừng và phản hồi đến muộn bị bỏ." }) : null,
      d.can_take ? change("Đưa vào repo của tôi", "task.take", { workspace: d.workspace_id, task: d.task_id, sha: d.diff_sha256 }, { confirm: `Ghi ${d.changed_files.length} tệp của diff đang hiện vào repo ${d.root}?` }) : null,
      h("a", { href: `#/log/${d.task_id}` }, "Xem nhật ký"))),
    d.conflicts?.length ? card("Xung đột", table(["Tệp", "Với"], d.conflicts.map((c) => [code(c.path), c.with]), "")) : null,
    d.proposals.filter((p) => !p.applied).map((p) => card(p.approved ? "Bản vá đã duyệt, chưa áp dụng" : "Bản vá chờ bạn duyệt",
      h("p", {}, code(p.hash)), p.changes.map((c) => [h("h3", {}, c.path), diffView(c.diff)]),
      p.approved ? null : h("div", { class: "actions" }, change("Duyệt bản vá này", "task.approve", { workspace: d.workspace_id, hash: p.hash }, { confirm: `Duyệt bản vá ${p.hash.slice(0, 12)} cho task này?` })))),
    card("Thay đổi trong task",
      d.diff_error ? h("p", { class: "error" }, d.diff_error) : d.diff ? diffView(d.diff) : empty("Task chưa đổi tệp nào."),
      d.diff_cut ? h("p", { class: "muted" }, "Diff quá dài hoặc có phần bị che, không đưa vào repo từ trang này được.") : null,
      d.merge && !d.can_take && d.changed_files.length ? [h("p", {}, "Tự đưa vào repo bằng lệnh:"), h("pre", {}, d.merge)] : null),
  ]],

  skills: ["Skills", "skills", (d) => [
    card("Hướng dẫn theo loại việc",
      workspacePicker(d.projects, skillProject, (v) => { skillProject = v; render() }),
      d.note ? h("p", { class: "muted" }, d.note) : null,
      table(["Skill", "Nguồn", "Bản", "Trạng thái", "Mô tả", "Thao tác"], d.skills.map((s) => [
        h("a", { href: `#/skills/${s.id}` }, s.id), s.scope, s.version,
        badge(s.state, { enabled: "good", modified: "warn", untrusted: "warn" }[s.state]), s.description,
        skillButtons(s),
      ]), "Chưa có skill nào.")),
  ]],

  skill: ["Skill", null, (d) => [
    card(d.id, facts([
      ["Nguồn", `${d.scope}${d.source ? `, ${d.source}` : ""}`], ["Bản", d.version], ["Trạng thái", badge(d.state)],
      ["Mô tả", d.description], ["Khi nào dùng", (d.triggers || []).join(", ") || "không ghi"], ["Cần", (d.needs || []).join(", ") || "không"],
      ["SHA-256", d.sha256 ? code(d.sha256) : "không"], ["Bản cũ", (d.previous || []).join(", ") || "không"],
    ]), skillButtons(d), h("a", { href: "#/skills" }, "Về danh sách")),
    card("Nội dung", d.body === null ? empty("Tệp đã bị sửa nên ntl không hiện nội dung.") : h("pre", { class: "wrap" }, d.body)),
  ]],

  harness: ["Harness", "harness", (d) => [
    h("p", { class: "muted" }, `Mỗi hồ sơ gửi tối đa ${d.parallel} yêu cầu cùng lúc (đổi: ntl settings parallel N).`),
    d.tasks.length ? d.tasks.map((t) => card(`${folder(t.root)}: task ${t.task_id.slice(0, 8)}`, facts([
      ["Trạng thái", badge(t.status)], ["Lý do", t.reason || "không"], ["Vòng sửa", `${t.round}/${t.max_rounds}`],
      ["Hết hạn sau", span(t.expires_in_s)],
      ["Token MCP", t.mcp_token ? `${t.mcp_token.calls_left} lượt gọi còn lại, ${span(t.mcp_token.expires_in_s)}` : "không có"],
      ["Test được phép", (t.tests_allowed || []).map((x) => `${x.id} (${x.timeout_s} giây)`).join(", ") || "không có"],
      ["Các bước ntl thấy", t.progress?.steps ? t.progress.steps.map((s) => badge(s.id, TONE[s.result])) : "chưa có"],
      t.interrupted_write ? ["Cảnh báo", badge("lần ghi trước bị ngắt: ntl resume", "bad")] : null,
    ]), table(["Bản vá", "Tệp", "Tình trạng"], t.plan.map((p) => [code(p.hash.slice(0, 12)), p.files.join(", "), p.applied ? "đã áp dụng" : p.approved ? "đã duyệt" : badge("chờ duyệt", "warn")]), "Chưa có bản vá đề xuất."),
      h("p", {}, taskLink(t), " xem diff, duyệt hoặc hủy"))) : empty("Không có task nào đang chạy."),
  ]],

  log: ["Nhật ký", "log", (d) => [
    card("Sự kiện của một task",
      h("label", { class: "field" }, "Task", h("select", { onchange: (e) => { location.hash = `#/log/${e.target.value}` } },
        h("option", { value: "" }, "Chọn task"),
        d.tasks.map((t) => h("option", { value: t.task_id, selected: t.task_id === d.task_id }, `${t.task_id.slice(0, 8)} ${folder(t.root)} (${STATUS[t.status]}) ${when(t.created_at)}`)))),
      d.events ? table(["Lúc", "Sự kiện", "Kết quả"], d.events.map((e) => [when(e.at), e.event,
        Object.entries(e.detail).map(([k, v]) => `${k}=${Array.isArray(v) ? v.join(", ") : v}`).join("  ")]), "Task này chưa ghi sự kiện nào.")
        : empty(d.tasks.length ? "Chọn một task để xem." : "Chưa có task nào.")),
    h("div", { id: "metrics" }),
  ]],

  updates: ["Cập nhật", "updates", (d) => [
    card("Bộ NTL", facts([
      ["Trạng thái", badge(d.ntl.status_code || d.ntl.status || "UNKNOWN")],
      ["Bản đang phục vụ trang này", d.running],
      ["Bản active trên đĩa", d.ntl.active || d.current],
      ["Ứng viên", d.ntl.candidate || "chưa có"],
      ["Bản tốt gần nhất", d.ntl.last_known_good || d.previous || "chưa có"],
      ["Nguồn ký tin cậy", d.ntl.source_configured ? "đã đặt thư mục gói cục bộ" : "chưa cấu hình"],
      ["Tự kiểm / cài", d.ntl.auto ? "đã bật cấu hình" : "tắt"],
      ["Có bộ kích hoạt", yes(d.ntl.trigger_available)],
      ["Kiểm lần cuối", when(d.ntl.last_check)],
      ["Lần kiểm tiếp", when(d.ntl.next_check)],
    ])),
    card("Các bản trên máy",
      table(["Bản", "Chữ ký", "Đưa vào lúc", "SHA-256 của binary"], d.versions.map((v) => [
        [v.version, v.current ? badge("đang dùng", "good") : null],
        badge({ VALID: "hợp lệ", MISSING: "không có", NO_TRUSTED_KEY: "chưa có khóa tin cậy" }[v.signature] || "không rõ", v.signature === "VALID" ? "good" : "warn"),
        when(v.staged_at), code(v.sha256),
      ]), "Chưa đặt bản nào cạnh bản đang dùng.")),
    card("Cập nhật NTL bằng terminal", h("p", {}, "Trang này chỉ đọc trạng thái đã lưu, không kiểm nguồn và không tự đổi bản."),
      h("pre", {}, "ntl update status\nntl update check\nntl update apply\nntl update auto on\nntl update auto off\nntl update rollback --yes")),
  ]],
}

function skillButtons(s) {
  if (s.scope === "repo") return "chỉ xem tên"
  const params = () => ({ skill: s.id, workspace: skillProject })
  return h("div", { class: "actions" }, s.state === "enabled" ? change("Tắt", "skills.disable", params) : change("Bật", "skills.enable", params))
}

function diffView(text) {
  const tone = (l) => (/^(\+\+\+|---|diff |index |new file|deleted file)/.test(l) ? "meta" : l.startsWith("@@") ? "hunk" : l.startsWith("+") ? "add" : l.startsWith("-") ? "del" : "")
  return h("pre", { class: "diff", tabindex: "0" }, text.replace(/\n$/, "").split("\n").map((l) => h("span", { class: tone(l) }, l || " ")))
}

const METRIC_NAMES = { tasks: "Task", rounds: "Vòng sửa", rounds_per_task: "Vòng mỗi task", red_green: "Đỏ thành xanh", repeated_failures: "Lỗi lặp lại", conflicts: "Xung đột", approvals: "Lượt duyệt", needs_click: "Phải bấm tay", waiting_card: "Chờ thẻ", delivery_unknown: "Không rõ đã gửi", test_timeouts: "Test quá giờ", keep_days: "Giữ (ngày)" }

async function metrics(run) {
  const { data } = await api("/api/page/metrics")
  if (run !== shown || !$("metrics")) return
  const counts = (o) => Object.entries(o || {}).map(([k, v]) => `${STATUS[k] || k}: ${v}`).join(", ") || "không có"
  $("metrics").replaceChildren(card("Số đo cục bộ",
    data.error ? failure(data) : data.metrics === "off" ? empty(data.note || "Đang tắt: ntl settings metrics on") : [
      facts([...Object.entries(METRIC_NAMES).filter(([k]) => data[k] !== undefined).map(([k, name]) => [name, String(data[k] ?? "chưa có")]),
        ["Kết quả task", counts(data.outcomes)], ["Bị từ chối khi mở", counts(data.open_rejections)]]),
      table(["Thời gian chờ", "Số mẫu", "Trung vị", "p95"], Object.entries(data.latency || {}).map(([k, v]) => [k, v.samples, v.p50_ms === null ? "chưa có" : `${v.p50_ms} ms`, v.p95_ms === null ? "chưa có" : `${v.p95_ms} ms`]), "Chưa có mẫu nào."),
    ]))
}

// ------------------------------------------------------------ routing

function route() {
  const [, name = "overview", arg = ""] = location.hash.split("/")
  if (name === "sessions" && arg) return { nav: "sessions", page: "task", query: `?task=${encodeURIComponent(arg)}` }
  if (name === "skills" && arg) return { nav: "skills", page: "skill", query: `?skill=${encodeURIComponent(arg)}&workspace=${skillProject}` }
  if (name === "skills") return { nav: "skills", page: "skills", query: `?workspace=${skillProject}` }
  if (name === "log") return { nav: "log", page: "log", query: arg ? `?task=${encodeURIComponent(arg)}` : "" }
  return PAGES[name]?.[1] ? { nav: name, page: name, query: "" } : { nav: "overview", page: "overview", query: "" }
}

async function render() {
  if (!csrf) return
  const run = ++shown
  const { nav, page, query } = route()
  const [title, , draw] = PAGES[page]
  document.title = `ntl: ${title}`
  for (const a of $("nav").children) a.toggleAttribute("aria-current", a.getAttribute("href") === `#/${nav}`)
  $("page").setAttribute("aria-busy", "true")
  let body
  try {
    const { data } = await api(`/api/page/${page}${query}`)
    body = data.error ? card(null, failure(data)) : draw(data)
  } catch (e) {
    console.error(e)
    body = card(null, h("p", { class: "error" }, "Không tải được trang này."))
  }
  if (run !== shown) return
  $("page").replaceChildren(h("h1", {}, title), ...[body].flat(2).filter(Boolean))
  $("page").removeAttribute("aria-busy")
  if (page === "log") metrics(run)
}

function lockState(seconds) {
  unlocked = seconds
  $("unlock").checked = seconds > 0
  $("left").textContent = seconds > 0 ? `còn ${Math.ceil(seconds / 60)} phút` : ""
  for (const b of document.querySelectorAll("button.change")) b.setAttribute("aria-disabled", String(!seconds))
}

function banner(text) {
  $("banner").textContent = text
  $("banner").hidden = !text
}

function expired(message = "Phiên đã hết hạn hoặc đã đăng xuất. Tải lại trang để đăng nhập.") {
  csrf = ""
  shown++
  clearTimeout(timer)
  lockState(0)
  if ($("confirm").open) $("confirm").close("no")
  banner(message)
  $("top").hidden = $("nav").hidden = true
  $("page").removeAttribute("aria-busy")
  $("page").replaceChildren()
  $("result").replaceChildren()
}

async function setUnlock(on) {
  const { data } = await api("/api/unlock", { on })
  lockState(data.unlocked_s || 0)
  // The reminder to unlock has done its work.
  if (on) $("result").querySelector(".warn")?.remove()
}

// Ask only while the tab is visible, and ever less often while nobody answers.
let wait = 5000
let timer = 0
async function poll() {
  clearTimeout(timer)
  if (!csrf || document.visibilityState !== "visible") return
  try {
    const { status, data } = await api("/api/ping")
    if (status !== 200) return
    if (wait !== 5000 || !$("banner").hidden) banner("")
    wait = 5000
    lockState(data.unlocked_s)
    if (data.profile !== profile) return expired("Hồ sơ đã đổi. Tải lại trang và xác nhận phiên mới.")
  } catch {
    banner("Mất kết nối: máy chủ trang quản trị không còn trả lời. Chạy ntl dashboard start rồi tải lại trang. Dữ liệu trên trang có thể đã cũ.")
    wait = Math.min(wait * 2, 60000)
  }
  clearTimeout(timer)
  timer = setTimeout(poll, wait)
}

/** Shows this browser's number until the user has typed it into a terminal. The number names the browser and lets nobody in. */
async function signIn() {
  let shownNumber = ""
  for (;;) {
    if (document.visibilityState === "visible") {
      const { status, data } = await api("/api/login", {})
      if (status !== 200) return banner(data.message)
      if (data.ok) return banner("")
      if (data.number !== shownNumber) {
        shownNumber = data.number
        $("page").replaceChildren(h("h1", {}, "Đăng nhập trang quản trị"),
          card("Gõ số này vào terminal đang chạy ntl dashboard", h("p", {}, `Hồ sơ: ${data.profile}`),
            h("p", { class: "number", id: "number" }, `${data.number.slice(0, 3)} ${data.number.slice(3)}`),
            h("p", {}, "Terminal không hỏi? Chạy: ", code(`ntl dashboard allow ${data.number}`)),
            h("p", { class: "muted" }, "Số có hiệu lực 3 phút và chỉ dùng cho đúng trình duyệt này. Không gõ số do người khác hay trang khác đưa cho bạn.")))
      }
    }
    await new Promise((done) => setTimeout(done, 1000))
  }
}

async function start() {
  if (!csrf) await signIn()
  const { status, data } = await api("/api/session")
  if (status !== 200) return
  csrf = data.csrf
  profile = data.profile
  $("profile").textContent = `Hồ sơ: ${profile}`
  $("top").hidden = $("nav").hidden = false
  lockState(data.unlocked_s)
  await render()
}

async function boot() {
  $("nav").replaceChildren(...Object.entries(PAGES).filter(([, p]) => p[1]).map(([name, [title]]) => h("a", { href: `#/${name}` }, title)))
  $("skip").addEventListener("click", (e) => { e.preventDefault(); $("main").focus() })
  $("unlock").addEventListener("change", (e) => setUnlock(e.target.checked))
  $("refresh").addEventListener("click", render)
  $("logout").addEventListener("click", async () => { await api("/api/logout", {}); expired() })
  $("confirm-yes").addEventListener("click", () => $("confirm").close("yes"))
  $("confirm-no").addEventListener("click", () => $("confirm").close("no"))
  $("emergency").addEventListener("click", async (e) => {
    if (!(await confirmed("Dừng khẩn cấp", "Ngắt tunnel của mọi hồ sơ (ChatGPT không gọi được máy này nữa) và hủy mọi task đang chạy?"))) return
    // The dialog was the explicit yes; the server still wants the switch on for a change.
    await setUnlock(true)
    await act("emergency", {}, "Dừng khẩn cấp", e.target)
    await setUnlock(false)
  })
  addEventListener("hashchange", () => { $("result").replaceChildren(); render() })
  document.addEventListener("visibilitychange", poll)
  try {
    await start()
    if (!csrf) return
    timer = setTimeout(poll, wait)
  } catch (e) {
    console.error(e)
    banner("Không nói chuyện được với máy chủ trang quản trị.")
  }
}

boot()
