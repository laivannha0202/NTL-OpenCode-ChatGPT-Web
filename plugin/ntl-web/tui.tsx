/** @jsxImportSource @opentui/solid */
// OpenCode 2.x slash commands for ntl. No provider, no hook and no model call: a command runs the ntl
// binary and shows the answer in a dialog. Nothing is written to the session, so a later model turn
// with some other provider can never receive a packet, a reply or a report.
import type { Plugin } from "@opencode/plugin/tui"
import { createSignal, onCleanup } from "solid-js"
import { spawn, spawnSync } from "node:child_process"
import { randomUUID } from "node:crypto"

const NTL_BIN = "__NTL_BIN__"
const PROTOCOL = 1
const MAX_OUTPUT = 4 * 1024 * 1024
const SPARE_ROWS = 16

type Mode = "auto" | "think"
interface Payload {
  text?: string
  files?: string[]
  mode?: Mode
  web_mcp?: boolean
  yes?: boolean
  copy?: boolean
  flag?: boolean
  full?: boolean
}
interface TestRow { id: string; outcome: string; ms: number }
type Result = Record<string, unknown>

function call(operation: string, sessionID: string, directory: string, payload: Payload, requestID: string, seconds: number) {
  return new Promise<Result>((resolve, reject) => {
    const child = spawn(NTL_BIN, ["rpc"], { stdio: ["pipe", "pipe", "ignore"] })
    const chunks: Buffer[] = []
    let size = 0
    const timer = setTimeout(() => child.kill("SIGTERM"), (seconds + 5) * 1000)
    child.on("error", () => reject(new Error(`Không chạy được ${NTL_BIN}. Cài lại bằng: ntl install`)))
    child.stdout.on("data", (chunk: Buffer) => {
      size += chunk.length
      if (size > MAX_OUTPUT) child.kill("SIGTERM")
      else chunks.push(chunk)
    })
    child.on("close", () => {
      clearTimeout(timer)
      try {
        const reply = JSON.parse(Buffer.concat(chunks).toString("utf8"))
        if (reply.protocol_version !== PROTOCOL || reply.request_id !== requestID) throw new Error("sai giao thức")
        if (reply.ok) resolve(reply.result)
        else reject(new Error(`[${reply.error.code}] ${reply.error.message}`))
      } catch (error) {
        reject(error instanceof SyntaxError ? new Error("ntl dừng giữa chừng. Kiểm tra: ntl status") : error)
      }
    })
    child.stdin.on("error", () => {}) // the close handler reports an early exit
    child.stdin.end(JSON.stringify({
      protocol_version: PROTOCOL,
      request_id: requestID,
      session_id: sessionID,
      workspace_id: null,
      operation,
      payload: { directory, ...payload },
      deadline: Math.floor(Date.now() / 1000) + seconds,
    }))
  })
}

/** A leading `auto` or `think` names the work of that mode in this session, whatever is selected; the rest is the command's own. */
function ofMode(input: string): Payload {
  const named = /^(auto|think)(?:\s+|$)/.exec(input)
  return named ? { mode: named[1] as Mode, text: input.slice(named[0].length) } : { text: input }
}

/** Leading `--file x --auto --think --yes --full` flags, then free text. */
function parseRequest(input: string): Payload {
  const payload: Payload = { files: [] }
  let rest = input.trim()
  for (;;) {
    const flag = /^--(file)\s+(?:"([^"]+)"|(\S+))\s*|^--(auto|think|yes|full)(?:\s+|$)/.exec(rest)
    if (!flag) break
    if (flag[1]) payload.files!.push(flag[2] ?? flag[3]!)
    else if (flag[4] === "yes") payload.yes = true
    else if (flag[4] === "full") payload.full = true
    else payload.mode = flag[4] as Mode
    rest = rest.slice(flag[0].length)
  }
  payload.text = rest
  return payload
}

const tests = (label: string, rows: unknown) =>
  ((rows as TestRow[] | undefined) ?? []).map((t) => `${label}: test ${t.id} ${t.outcome} (${t.ms} ms)`)

const pasteSteps = (r: Result, packet: unknown, sameChat = false) => [
  r.copied ? "Gói đã nằm trong clipboard." : `Chưa chép được vào clipboard. Mở tệp: ${packet}`,
  sameChat
    ? "1. Dán tiếp vào đúng đoạn chat cũ và gửi. Tệp không đổi không được gửi lại."
    : "1. Mở chatgpt.com, tự chọn chế độ, dán (Ctrl+V) và gửi.",
  "2. Bấm Copy ở khối JSON trong câu trả lời.",
  "3. Quay lại đây, gõ /ntl-apply. ntl đọc khối JSON từ clipboard.",
]

interface Pick { path: string; reasons: string[]; lines?: [number, number][] }

const picked = (r: Result) =>
  ((r.selection as Pick[] | undefined) ?? []).map(
    (p) => `  ${p.path}${p.lines?.length ? ` dòng ${p.lines.map(([a, b]) => `${a}-${b}`).join(", ")}` : ""} (${p.reasons.join(", ")})`,
  )

const leftOut = (r: Result) => ((r.skipped as { path: string; reason: string }[] | undefined) ?? []).map((s) => `  không gửi ${s.path} (${s.reason})`)

function showPack(r: Result): string {
  const web = r.channel === "web_mcp"
  return [
    `Task ${r.task_id}: ${r.status}`,
    ...(r.note ? [`Lưu ý: ${r.note}`] : []),
    ...tests("Trước khi sửa", r.baseline),
    ...(web ? [] : ["Tệp trong gói:", ...picked(r), ...leftOut(r)]),
    `Chế độ yêu cầu: ${r.requested_mode}. Xác nhận: ${r.confirmed_mode} (ntl không đọc được giao diện ChatGPT)`,
    ...(web
      ? [r.copied ? "Prompt MCP đã nằm trong clipboard." : `Mở tệp: ${r.packet}`, "Dán một lần vào ChatGPT có plugin ntl.", "/ntl-status tự cập nhật trong lúc ChatGPT làm việc."]
      : pasteSteps(r, r.packet)),
  ].join("\n")
}

const changedLines = (r: Result) =>
  ((r.changed_lines as { path: string; lines: string[] }[] | undefined) ?? []).map((c) => `Dòng đã đổi: ${c.path} ${c.lines.join(", ")}`)

function showFollow(r: Result): string {
  return [
    `Task ${r.task_id}: ${r.status}, lượt ${r.generation}`,
    `Chế độ yêu cầu: ${r.requested_mode}. Xác nhận: ${r.confirmed_mode}`,
    ...(r.channel === "web_mcp"
      ? [r.copied ? "Prompt MCP đã nằm trong clipboard." : `Mở tệp: ${r.packet}`]
      : pasteSteps(r, r.packet, true)),
    "Đã mở đoạn chat mới? Hủy bằng /ntl-cancel rồi /ntl-resume để có gói đầy đủ.",
  ].join("\n")
}

interface Dimension { id: string; state: string; checked_at: string | number | null; why: string | null; next: string }

const when = (at: string | number | null) => (typeof at === "number" ? new Date(at * 1000).toLocaleString("vi-VN") : (at ?? "chưa kiểm tra"))

function showModes(r: Result): string {
  const rows = r.modes as { mode: string; selected: boolean; in_models: boolean; mode_evidence: string; account_access: string; manual: string; missing: string | null; next: string }[]
  const relay = r.relay as { mode: string; card: string; turn: string | null; remote: string | null }[]
  const label: Record<string, string> = {
    opencode_to_chatgpt: "OpenCode mở lượt trên ChatGPT Web",
    chatgpt_to_ntl: "ChatGPT gọi ntl qua MCP",
    reply_in_opencode: "Câu trả lời về OpenCode",
  }
  return [
    ...rows.flatMap((m) => [
      `${m.selected ? "●" : "○"} ${m.mode}: /models ${m.in_models ? "CÓ" : "KHÔNG"}, ${m.mode_evidence}, dán tay ${m.manual}, tài khoản ${m.account_access}`,
      ...(m.missing ? [`  Còn thiếu: ${m.missing}. Cách thử: ${m.next}`] : []),
    ]),
    ...relay.flatMap((l) => [
      `Phiên này, ${l.mode}: thẻ NTL ${l.card === "open" ? "đang mở" : "không mở"}, lượt ${l.turn ?? "chưa có"}`,
      ...(l.remote ? [`  ${l.remote}: đã hủy trên máy, ChatGPT có thể vẫn đang trả lời. Bấm Dừng trên web nếu cần`] : []),
    ]),
    "",
    ...(r.dimensions as Dimension[]).flatMap((d) => [
      `${label[d.id] ?? d.id}: ${d.state} (${when(d.checked_at)})`,
      ...(d.why ? [`  Vì sao: ${d.why}`] : []),
      `  Tiếp theo: ${d.next}`,
    ]),
    "",
    String(r.reason),
    "Chọn cho phiên này: /ntl-modes auto hoặc /ntl-modes think",
  ].join("\n")
}

function showApply(r: Result): string {
  if (r.answered)
    return [
      `Task ${r.task_id}: ${r.status}`,
      "ChatGPT trả lời (ntl không kiểm chứng):",
      String(r.answer),
      "",
      "Bằng chứng từ máy này:",
      ...changedLines(r),
      ...tests("Test", r.tests),
    ].join("\n")
  const files = ((r.files as { path: string }[] | undefined) ?? []).map((f) => f.path)
  return [
    `Task ${r.task_id}: ${r.status}. ${r.reason ?? ""}${r.replayed ? " (phản hồi đã nhận trước đó, không ghi lại)" : ""}`,
    `Đã sửa: ${files.join(", ")}`,
    ...tests("Sau khi sửa", r.tests),
    ...(r.next_packet ? ["", "Gói tiếp theo có lỗi thật:", ...pasteSteps(r, r.next_packet, true)] : ["Xem diff: /ntl-report. Hỏi tiếp: /ntl-follow câu hỏi"]),
  ].join("\n")
}

interface Told {
  state: string; answer: string | null; late: boolean | null; answers_this_request: boolean
  shown_in_opencode_at: number | null; files: { name: string }[]; viewed: string[]
}

/** ChatGPT's words, kept apart from what ntl saw itself. */
function words(turn: Told | null): string[] {
  if (!turn) return []
  const state: Record<string, string> = {
    REPLY_MISSING: "THIẾU LỜI GPT. Việc trên máy vẫn đầy đủ ở dưới",
    CANCELLED: "bạn đã hủy", EXPIRED: "hết thời gian chờ", DELIVERY_UNKNOWN: "chưa rõ đoạn chat đã nhận yêu cầu chưa, không tự gửi lại",
  }
  const about = turn.answers_this_request ? "Lời của ChatGPT cho yêu cầu này" : "Lời của ChatGPT cho một yêu cầu TRƯỚC ĐÓ"
  return [
    `Yêu cầu gần nhất: ${state[turn.state] ?? turn.state}`,
    ...(turn.files.length ? [`Tệp gửi kèm: ${turn.files.length}, ChatGPT đã mở: ${turn.viewed.length}`] : []),
    ...(turn.answer
      ? [`${about}${turn.late ? ", nộp muộn" : ""}${turn.shown_in_opencode_at ? "" : ", CHƯA HIỆN trong phiên"} (ntl không kiểm chứng):`, turn.answer]
      : ["Không có lời nào của ChatGPT được lưu."]),
    "",
    "Bằng chứng do ntl ghi trên máy:",
  ]
}

const showFiles = (r: Result) =>
  [
    ...(r.added ? [`Đã thêm ${(r.added as string[]).length} phần.`] : []),
    ...(typeof r.removed === "number" ? [`Đã bỏ ${r.removed} phần.`] : []),
    ...(typeof r.moved === "number" ? [`Cả khay sẽ đi tới ${r.mode}.`] : []),
    r.preview ? `Đi cùng yêu cầu kế tiếp, theo thứ tự này, sau các tệp dán thẳng vào ô nhập:\n${r.preview}` : "Khay trống. Yêu cầu kế tiếp chỉ gửi tệp bạn dán thẳng vào ô nhập.",
    "",
    "Ảnh có thể chứa mật khẩu hay thông tin riêng. Xem lại trước khi gửi.",
    "Dán ảnh từ clipboard: /ntl-paste. Bỏ: /ntl-files remove <id>, hoặc remove all. Tự hết hạn sau 1 giờ.",
  ].join("\n")

interface Beside { task_id: string; mode: string; status: string }

/** The same session may have work in the other mode, with a patch of its own. */
const beside = (r: Result, command: string) =>
  ((r.beside as Beside[] | undefined) ?? []).map((t) => `Phiên này còn một việc khác ở ${t.mode} (${t.status}), bản vá riêng. Xem nó: chọn ${t.mode} trong /models rồi gõ lại /${command}`)

function showReport(r: Result): string {
  return [
    `Chế độ: ${r.requested_mode}`,
    ...beside(r, "ntl-report"),
    ...words(r.turn as Told | null),
    `Task ${r.task_id}: ${r.status}. ${r.reason}`,
    ...tests("Trước", r.before),
    ...tests("Sau", r.after),
    `Người thực thi: ${r.executor}`,
    ...changedLines(r),
    ...(r.can_take ? [`Đưa bản này vào cây chính: /ntl-take${(r.beside as Beside[]).length ? ` ${r.requested_mode}` : ""}`] : []),
    `Worktree: ${r.worktree}`,
    `Vòng sửa: ${r.rounds}. Số lần dán: ${r.user_pastes}. Phí: ${r.cost}`,
    r.patch_in === "MAIN_TREE" ? "Bản vá đã có trong cây chính." : r.merge ? `Đưa vào repo gốc khi bạn đồng ý: ${r.merge}` : `CONFLICT, chưa đưa vào repo gốc được: ${(r.conflicts as { path: string; with: string }[]).map((c) => `${c.path} (${c.with})`).join(", ")}. Bản vá: ${r.patch_file}`,
    "",
    String(r.diff || "(không có thay đổi)"),
  ].join("\n")
}

function showStatus(r: Result): string {
  const waiting = r.waiting_approval as string[]
  const token = r.mcp_token as { expires_in_s: number; calls_left: number } | null
  const run = r.progress as { state: string; reason: string | null; origin: string; steps: { id: string; result: string }[] } | null
  return [
    `Task ${r.task_id}: ${r.status}. ${r.reason}`,
    `Vòng ${r.round}/${r.max_rounds}, lượt ${r.generation}`,
    ...(r.interrupted_write ? ["Có lần ghi dở. Dùng /ntl-resume"] : []),
    ...(r.skill ? [`Skill: ${r.skill}`] : []),
    ...((r.plan as string[] | undefined) ?? []).map((step, i) => `Kế hoạch ${i + 1}. ${step}`),
    ...waiting.map((hash) => `Chờ duyệt: /ntl-approve ${hash}`),
    ...(token ? [`Token MCP: còn ${Math.floor(token.expires_in_s / 60)} phút, ${token.calls_left} lần gọi`] : []),
    ...(run
      ? [
          `Tiến độ do ntl ghi, không phải lời của ChatGPT: ${run.state}${run.reason ? `, ${run.reason}` : ""}. Nguồn gọi: ${run.origin}`,
          `  ${run.steps.map((s) => `${s.result === "PASS" ? "✓" : "·"} ${s.id}`).join("  ")}`,
        ]
      : []),
    ...tests("Test", r.tests),
  ].join("\n")
}

const showTake = (r: Result) =>
  [
    `Chế độ: ${r.mode}`,
    ...beside(r, "ntl-take"),
    r.taken ? "ĐÃ GHI vào cây chính, chưa commit." : `CHƯA GHI. Đồng ý với đúng diff này thì gõ:\n/ntl-take ${(r.beside as Beside[]).length ? `${r.mode} ` : ""}${r.diff_sha256}`,
    `Tệp: ${(r.files as string[]).join(", ")}`,
    "",
    String(r.diff),
  ].join("\n")

const showDoctor = (r: Result) =>
  (r.checks as { id: string; result: string; detail: string }[]).map((c) => `${c.result} ${c.id}: ${c.detail}`).join("\n") +
  `\nChế độ cao nhất: ${r.highest_mode}`

const plain = (r: Result) => Object.entries(r).filter(([, v]) => v !== null).map(([k, v]) => `${k}: ${v}`).join("\n")

const plugin: Plugin.Definition = {
  id: "ntl-web",
  setup(context) {
    const session = () => {
      const route = context.ui.router.current()
      return route.type === "session" ? route.sessionID : ""
    }

    /** What `/models` has selected, when it is one of ntl's. */
    const selected = (): { mode?: Mode } => {
      const model = context.ui.model.current()
      return model?.providerID === "ntl-web" ? { mode: model.modelID as Mode } : {}
    }

    // OpenCode opens a session in the mode it was left in. `ntl go think` means Think, whatever that was.
    const [beginSession, beginMode] = (process.env.NTL_BEGIN ?? "").split(":")
    if (beginSession && beginMode)
      context.client.session.switchModel({ sessionID: beginSession, model: { id: beginMode, providerID: "ntl-web" } }).catch(() =>
        context.ui.toast.show({ title: "ntl", message: `Chưa chọn sẵn được ${beginMode}. Xem tên model dưới ô nhập, hoặc chọn trong /models`, variant: "warning" }))

    /** `refresh` keeps the text current until the dialog closes. */
    const show = (title: string, first: string, refresh?: () => Promise<string>) => {
      // An xlarge dialog is 116 columns; long lines wrap at roughly 108.
      const height = (lines: string[]) => lines.reduce((sum, line) => sum + Math.max(1, Math.ceil(line.length / 100)), 1)
      const color = (line: string) =>
        line.startsWith("+") ? context.theme.text.feedback.success.base : line.startsWith("-") ? context.theme.text.feedback.error.base : context.theme.text.base
      const [text, set] = createSignal(first)
      const lines = () => text().split("\n")
      // The dialog is built again whenever a signal read while building it changes, so its rows are counted here.
      const slots = Array.from({ length: lines().length + (refresh ? SPARE_ROWS : 0) }, (_, i) => i)
      const colors = lines().map(color)
      context.ui.dialog.show(() => {
        if (refresh) {
          let busy = false
          const timer = setInterval(async () => {
            if (busy) return
            busy = true
            // A failed refresh leaves the last answer on screen.
            await refresh().then(set, () => {})
            busy = false
          }, 2000)
          onCleanup(() => clearInterval(timer))
        }
        return (
          <box paddingLeft={2} paddingRight={2} paddingBottom={1} flexDirection="column">
            <text fg={context.theme.text.base}>{`${title}   (Esc để đóng)`}</text>
            <scrollbox marginTop={1} height={Math.min(height(lines()), Math.max(8, Math.floor(context.renderer.height * 0.6)))} focused>
              {slots.map((i) => <text fg={colors[i] ?? context.theme.text.base}>{() => (i < lines().length ? lines()[i] || " " : "")}</text>)}
            </scrollbox>
          </box>
        )
      })
      context.ui.dialog.set({ size: "xlarge" })
    }

    const add = (name: string, title: string, operation: string, render: (r: Result) => string, payload?: (text: string) => Payload, seconds = 900) => ({
      id: `ntl.${name}`,
      title,
      group: "ntl",
      palette: true as const,
      // Without `arguments`, one Enter in the completion menu runs the command at once. A payload that takes no text needs none.
      slash: payload?.length ? { name, arguments: true as const } : { name },
      async run(input?: string) {
        const directory = (context.location ?? context.data.location.default())?.directory
        if (!directory) return context.ui.toast.show({ title: "ntl", message: "OpenCode chưa mở thư mục dự án nào", variant: "error" })
        context.ui.toast.show({ title: "ntl", message: `/${name} đang chạy`, duration: 2000 })
        // A palette launch passes no input. A slash launch may pass the arguments alone or the whole line.
        const text = (input ?? "").replace(new RegExp(`^/?${name}(?=\\s|$)`), "").trim()
        try {
          const id = session()
          const ask = () => call(operation, id, directory, { copy: true, ...payload?.(text) }, randomUUID(), seconds)
          const result = await ask()
          // Only status of an MCP task moves on its own; every other command would repeat an action.
          const live = operation === "status" && result.channel === "web_mcp"
          show(`/${name}`, render(result), live ? async () => render(await ask()) : undefined)
        } catch (error) {
          show(`/${name}`, error instanceof Error ? error.message : String(error))
        }
      },
    })

    const commands = [
      add("ntl", "Tạo gói cho ChatGPT Web: [--think|--auto] [--file tệp] [--yes] yêu cầu", "pack", showPack, (t) => parseRequest(t)),
      add("ntl-mcp", "Như /ntl nhưng ChatGPT tự gọi tool qua MCP đã kết nối", "pack", showPack, (t) => ({ ...parseRequest(t), web_mcp: true })),
      add("ntl-follow", "Hỏi hoặc yêu cầu tiếp trên task đã xong: [--think|--auto] [--full] câu hỏi", "follow", showFollow, (t) => parseRequest(t)),
      add("ntl-more", "Gửi thêm tệp hoặc dòng cho gói đang chờ: tệp, hoặc tệp:đầu-cuối", "more", showPack, (t) => ({ files: t.split(/\s+/).filter(Boolean) })),
      add("ntl-modes", "Auto và Think: trạng thái, và chọn cho phiên này", "modes", showModes, (t) => (t === "auto" || t === "think" ? { mode: t } : {}), 30),
      add("ntl-apply", "Vá theo JSON trong clipboard, chạy test, báo kết quả", "apply", showApply),
      add("ntl-approve", "Duyệt bản vá MCP theo hash", "approve", plain, (text) => ({ text }), 30),
      add("ntl-status", "Trạng thái việc của chế độ đang chọn", "status", showStatus, () => selected(), 30),
      add("ntl-report", "Câu trả lời, test và diff của chế độ đang chọn", "report", showReport, () => selected(), 30),
      add("ntl-take", "Đưa bản vá đã đạt test vào cây chính. Không ghi gì cho tới khi bạn nhắc lại hash. Thêm --prefer khi hai phiên sửa cùng tệp", "take", showTake, (t) => ({ ...selected(), ...ofMode(t.replace(/--prefer/, "").trim()), flag: /--prefer/.test(t) })),
      add("ntl-pair", "Đoạn chat cũ không còn: ghép đoạn chat mới ngay cho yêu cầu đang chờ", "pair", plain, undefined, 30),
      add("ntl-chat", "Nhớ địa chỉ đoạn chat của phiên này. Bỏ trống để lấy từ clipboard", "chat", plain, (text) => ({ text }), 30),
      add("ntl-paste", "Đưa ảnh trong clipboard vào yêu cầu kế tiếp, khi terminal không dán được ảnh", "files", showFiles, () => ({ text: "paste", ...selected() }), 60),
      add("ntl-files", "Tệp sẽ đi cùng yêu cầu kế tiếp. Thêm: add <tệp>. Gửi cho chế độ đang chọn: use. Bỏ: remove <id> hoặc remove all", "files", showFiles, (text) => ({ text, ...selected() }), 60),
      add("ntl-cancel", "Hủy việc của yêu cầu gần nhất trong phiên", "cancel", plain, undefined, 30),
      add("ntl-resume", "Tiếp tục task ntl. Thêm rollback để bỏ lần ghi dở", "resume", plain, (t) => ({ flag: t === "rollback" })),
      add("ntl-doctor", "Kiểm tra môi trường. Thêm live để kiểm tra tunnel", "doctor", showDoctor, (t) => ({ flag: t === "live" }), 60),
    ]
    // A command, not a provider: the shared server must never see the user's NTL prompt.
    let launching = false
    const auto = {
      id: "ntl.auto",
      title: "Mở GPT Web Free Auto trong OpenCode cách ly",
      group: "ntl",
      palette: true as const,
      slash: { name: "ntl-auto" },
      async run() {
        if (launching) return
        const directory = (context.location ?? context.data.location.default())?.directory
        if (!directory || !process.stdin.isTTY || !process.stdout.isTTY) {
          context.ui.toast.show({ title: "ntl", message: "Mở ntl-oc trong terminal của dự án.", variant: "error" })
          return
        }
        launching = true
        try {
          await context.renderer.suspend()
          try {
            const result = spawnSync(NTL_BIN, ["go", "auto"], { cwd: directory, stdio: "inherit" })
            if (result.error || result.status !== 0) throw new Error("Không mở được Auto. Xem lỗi bằng ntl go auto.")
          } finally {
            await context.renderer.resume()
          }
          context.ui.toast.show({ title: "ntl", message: "Đã thoát Auto. Đây là OpenCode thường.", variant: "info" })
        } catch {
          context.ui.toast.show({ title: "ntl", message: "Phiên Auto bị dừng. Chạy ntl go auto để xem lỗi.", variant: "error" })
        } finally {
          launching = false
        }
      },
    }
    if (process.env.NTL_CONFIRMED === undefined && process.env.NTL_XDG_CONFIG_HOME === undefined)
      context.keymap.layer(() => ({ mode: "global", commands: [auto] }))
    context.keymap.layer(() => ({ mode: "global", commands }))
  },
}

export default plugin
