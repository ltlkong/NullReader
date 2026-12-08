import claudeCode from "@lobehub/icons-static-svg/icons/claude-color.svg";
import codex from "@lobehub/icons-static-svg/icons/codex-color.svg";
import cursor from "@lobehub/icons-static-svg/icons/cursor.svg";
import geminiCli from "@lobehub/icons-static-svg/icons/geminicli-color.svg";
import copilot from "@lobehub/icons-static-svg/icons/githubcopilot.svg";
import windsurf from "@lobehub/icons-static-svg/icons/windsurf.svg";

/** An AI agent and how it is told of an MCP server spoken to over Streamable HTTP. */
export type Agent = {
  id: string;
  name: string;
  /** The address of its logo. */
  logo: string;
  /** Its logo is drawn in black alone, so it is turned light on a dark console. */
  mono?: boolean;
  /** The file the setup is written in; without one, the setup is run in a terminal. */
  file?: string;
  setup: (url: string) => string;
};

/** The server's name in every agent's list. */
const NAME = "nullreader";

const json = (value: unknown) => JSON.stringify(value, null, 2);

export const AGENTS: readonly [Agent, ...Agent[]] = [
  {
    id: "claude-code",
    name: "Claude Code",
    logo: claudeCode,
    setup: (url) => `claude mcp add --transport http ${NAME} ${url}`,
  },
  {
    id: "codex",
    name: "Codex",
    logo: codex,
    setup: (url) => `codex mcp add ${NAME} --url ${url}`,
  },
  {
    id: "gemini",
    name: "Gemini CLI",
    logo: geminiCli,
    setup: (url) => `gemini mcp add --transport http ${NAME} ${url}`,
  },
  {
    id: "cursor",
    name: "Cursor",
    logo: cursor,
    mono: true,
    file: "~/.cursor/mcp.json",
    setup: (url) => json({ mcpServers: { [NAME]: { url } } }),
  },
  {
    id: "copilot",
    name: "Copilot",
    logo: copilot,
    mono: true,
    file: ".vscode/mcp.json",
    setup: (url) => json({ servers: { [NAME]: { type: "http", url } } }),
  },
  {
    id: "windsurf",
    name: "Windsurf",
    logo: windsurf,
    mono: true,
    file: "~/.codeium/windsurf/mcp_config.json",
    setup: (url) => json({ mcpServers: { [NAME]: { serverUrl: url } } }),
  },
];
