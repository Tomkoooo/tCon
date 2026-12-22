// The card key `role:` and the roster subagent it names. Keep in step with `ROLES` in
// crates/tcon-core/src/tasks/roster.rs.

export const ROLES: { id: string; label: string; agent: string }[] = [
  { id: "planner", label: "Planner", agent: "tcon-ecc-planner" },
  { id: "architect", label: "Architect", agent: "tcon-ecc-architect" },
  { id: "review", label: "Code review", agent: "tcon-ecc-code-reviewer" },
  { id: "security", label: "Security", agent: "tcon-ecc-security-reviewer" },
  { id: "tdd", label: "Test first", agent: "tcon-ecc-tdd-guide" },
  { id: "build", label: "Build errors", agent: "tcon-ecc-build-error-resolver" },
  { id: "e2e", label: "End-to-end tests", agent: "tcon-ecc-e2e-runner" },
  { id: "docs", label: "Docs", agent: "tcon-ecc-doc-updater" },
];

export function cardRole(task: { extra?: [string, string][] }): string {
  const raw = task.extra?.find(([k]) => k === "role")?.[1] ?? "";
  return raw.trim().replace(/^"+|"+$/g, "");
}

export const roleAgent = (role: string): string => ROLES.find((r) => r.id === role)?.agent ?? "";
