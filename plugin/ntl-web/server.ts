// OpenCode loads a local plugin's TUI part only when its server part loads. All behavior is in tui.tsx.
import type { Plugin } from "@opencode/plugin"

const plugin: Plugin.Plugin = { id: "ntl-web", setup() {} }

export default plugin
