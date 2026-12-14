import type { ExtensionAPI, ExtensionContext } from "@oh-my-pi/pi-coding-agent";

const CARRIER = process.env.LORE_RS || "lore-rs";
const HOOK_TIMEOUT_MS = 15_000;
/** omp gives `session_shutdown` handlers 2 s; the hook only starts a job. */
const END_TIMEOUT_MS = 1_500;
const EVIDENCE_TIMEOUT_MS = 2_000;

interface Session {
	id: string;
	file: string;
	cwd: string;
}

export default function lore(pi: ExtensionAPI): void {
	// LORE's own provider calls run with LORE_SKIP set: nothing to inject,
	// review or record there.
	if (process.env.LORE_SKIP) return;

	let injected = false;
	// The session this process last saw, so a switch or branch can end it.
	let current: Session | undefined;
	const track = (ctx: ExtensionContext) => {
		current = sessionOf(ctx) ?? current;
	};
	const reinject = (_event: unknown, ctx: ExtensionContext) => {
		injected = false;
		track(ctx);
	};
	pi.on("session_start", reinject);
	pi.on("session_clear", reinject);
	pi.on("session_compact", reinject);

	// Reviews follow the user's own conversation, never a subagent's.
	const main = (ctx: ExtensionContext) => ctx.agent.kind === "main";

	// A switch or branch leaves the previous session file behind for good:
	// review it now, as Codex and Claude Code do at session end.
	const leave = async (previous: string | undefined, ctx: ExtensionContext) => {
		injected = false;
		const left = current;
		track(ctx);
		if (!main(ctx) || !left || !previous || left.file !== previous) return;
		await review("session-end", left, END_TIMEOUT_MS);
	};
	pi.on("session_switch", (event, ctx) => leave(event.previousSessionFile, ctx));
	pi.on("session_branch", (event, ctx) => leave(event.previousSessionFile, ctx));

	pi.on("session_before_compact", async (_event, ctx) => {
		const session = sessionOf(ctx);
		if (main(ctx) && session) await review("pre-compact", session, HOOK_TIMEOUT_MS);
		// No result: the compaction goes ahead unchanged.
		return undefined;
	});

	pi.on("session_shutdown", async (_event, ctx) => {
		const session = sessionOf(ctx);
		if (main(ctx) && session) await review("session-end", session, END_TIMEOUT_MS);
	});

	pi.on("tool_result", (event, ctx) => {
		// A call made from inside `eval` or `bash` has no line of its own in
		// the session file, so nothing could join its outcome.
		if (process.env.LORE_TOOL_EVIDENCE === "0" || !main(ctx) || event.parentToolCallId) return undefined;
		const id = ctx.sessionManager.getSessionId();
		if (!id) return undefined;
		const input = {
			hook_event_name: "PostToolUse",
			cwd: ctx.cwd,
			session_id: id,
			tool_use_id: event.toolCallId,
			tool_name: event.toolName,
			is_error: event.isError === true,
		};
		// Not awaited: an observation never holds up the turn.
		void run(["tool-evidence", "hook", "--engine", "omp", "--event", "PostToolUse"], input, EVIDENCE_TIMEOUT_MS).catch(
			error => pi.logger.warn(`LORE tool evidence failed: ${error}`),
		);
		return undefined;
	});

	pi.on("before_agent_start", async (event, ctx) => {
		track(ctx);
		if (event.reason === "revive") return;
		const hookEvent = injected ? "prompt" : "session-start";
		// Set before awaiting: a compaction during the hook must still re-arm injection.
		injected = true;
		try {
			const output = await run(["hook", "--engine", "omp", "--event", hookEvent], {
				cwd: ctx.cwd,
				prompt: event.prompt ?? "",
			});
			const context = output ? JSON.parse(output).hookSpecificOutput?.additionalContext : undefined;
			if (context) return { message: { customType: "lore", content: context, display: false } };
		} catch (error) {
			pi.logger.warn(`LORE ${hookEvent} hook failed: ${error}`);
		}
	});

	async function review(event: "pre-compact" | "session-end", session: Session, timeout: number): Promise<void> {
		try {
			await run(
				["hook", "--engine", "omp", "--event", event],
				{ cwd: session.cwd, session_id: session.id, transcript_path: session.file },
				timeout,
			);
		} catch (error) {
			pi.logger.warn(`LORE ${event} hook failed: ${error}`);
		}
	}
}

/** The session as it is now: read at event time, never cached across a switch. */
function sessionOf(ctx: ExtensionContext): Session | undefined {
	const id = ctx.sessionManager.getSessionId();
	const file = ctx.sessionManager.getSessionFile();
	return id && file ? { id, file, cwd: ctx.sessionManager.getCwd() } : undefined;
}

async function run(args: string[], input: object, timeout = HOOK_TIMEOUT_MS): Promise<string> {
	const child = Bun.spawn([CARRIER, ...args], {
		stdin: new Blob([JSON.stringify(input)]),
		stdout: "pipe",
		stderr: "pipe",
		timeout,
		env: { ...process.env, LORE_ENGINE: "omp" },
	});
	const [stdout, stderr, code] = await Promise.all([
		new Response(child.stdout).text(),
		new Response(child.stderr).text(),
		child.exited,
	]);
	if (code !== 0) throw new Error(`${CARRIER} exited ${code}: ${stderr.trim()}`);
	return stdout.trim();
}
