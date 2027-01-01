import type { Plugin } from "@opencode/plugin"

const plugin: Plugin.Plugin = {
  id: "ntl-web",
  async setup({ session }) {
    // Only the isolated launcher sets this (even when its list of confirmations is empty).
    if (process.env.NTL_CONFIRMED === undefined) return
    const scope = { providerID: "ntl-web" }
    const ids = new Map<string, string>()
    await session.hook("prompt", (event) => {
      event.metadata = { ...event.metadata, ntlMessageID: event.messageID }
    })
    // Use the admitted message, not the latest keypress: another prompt may already be queued.
    await session.hook("context", ({ sessionID, messages }) => {
      const id = messages.findLast(m => m.role === "user")?.metadata?.ntlMessageID
      if (typeof id === "string" && /^msg_[a-zA-Z0-9_-]{1,120}$/.test(id)) ids.set(sessionID, id)
      else ids.delete(sessionID)
    }, scope)
    await session.hook("model.request", ({ headers, sessionID, kind }) => {
      const id = ids.get(sessionID)
      if (kind === "primary" && id) headers["x-ntl-client-message-id"] = id
    }, scope)
    await session.hook("experimental.idle", ({ sessionID }) => { ids.delete(sessionID) })
  },
}

export default plugin
