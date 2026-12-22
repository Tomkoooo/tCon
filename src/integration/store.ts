// Claude integration: the tcon-tasks skill in every Claude account's config dir, the shared
// links of extra accounts (~/.claude-accounts/<id> → ~/.claude) and leftover account folders.
// Checked and synced shortly after launch (so an app update brings every copy up to date) and
// on demand from Settings → Claude integration.
import { create } from "zustand";
import { api } from "../api";
import { hasBackend } from "../tasks/api";
import { useAccounts } from "../store/accounts";
import { useTheming } from "../theming/store";
import type { LinkIssue, OrphanDir, RouterStatus, SkillStatus } from "../types";

/** Install the skill into accounts that don't have it (default on). */
export const KEEP_SKILL_SETTING = "claude.skill.keepInstalled";
export const keepSkillInstalled = () => useTheming.getState().settings[KEEP_SKILL_SETTING] !== false;

interface IntegrationState {
  appVersion: string | null;
  skills: SkillStatus[];
  router: RouterStatus[];
  /** role agents per config dir */
  roster: RouterStatus[];
  /** account config dir → link problems */
  links: Record<string, LinkIssue[]>;
  orphans: OrphanDir[];
  checking: boolean;
  lastChecked: number | null;
  error: string | null;
  /** Read-only status of skills, links and orphan folders. */
  check(): Promise<void>;
  /** Re-link missing items, then update / install the skill everywhere. Returns a summary. */
  updateAll(installMissing?: boolean): Promise<string>;
  /** Fix every account's links (real folders are moved aside). Returns the backup paths. */
  repairLinks(): Promise<string[]>;
  removeOrphan(dir: string): Promise<void>;
}

async function configDirs(): Promise<string[]> {
  const home = await api.homeDir();
  return [`${home}/.claude`, ...accountDirs()];
}
const accountDirs = () =>
  useAccounts
    .getState()
    .accounts.map((a) => a.configDir)
    .filter((d): d is string => !!d);

const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;

export const useIntegration = create<IntegrationState>((set, get) => ({
  appVersion: null,
  skills: [],
  router: [],
  roster: [],
  links: {},
  orphans: [],
  checking: false,
  lastChecked: null,
  error: null,

  async check() {
    if (!hasBackend()) return;
    set({ checking: true });
    try {
      const dirs = await configDirs();
      const [report, links, orphans] = await Promise.all([
        api.skillStatus(dirs),
        api.accountCheckLinks(accountDirs()),
        api.accountOrphans(accountDirs()),
      ]);
      set({
        appVersion: report.appVersion,
        skills: report.statuses,
        router: report.router,
        roster: report.roster,
        links: Object.fromEntries(links.map((l) => [l.dir, l.issues])),
        orphans,
        lastChecked: Date.now(),
        error: null,
      });
    } catch (e) {
      set({ error: String(e) });
    } finally {
      set({ checking: false });
    }
  },

  async updateAll(installMissing = true) {
    if (!hasBackend()) return "";
    set({ checking: true });
    try {
      // Missing links are created (never replaced) so accounts share ~/.claude/skills.
      await Promise.all(accountDirs().map((d) => api.accountPrepareDir(d).catch(() => undefined)));
      const report = await api.skillSync(await configDirs(), installMissing);
      set({
        appVersion: report.appVersion,
        skills: report.statuses,
        router: report.router,
        roster: report.roster,
        error: null,
      });
      const updated = report.statuses.filter((s) => s.updated).length;
      const failed = report.statuses.filter((s) => s.error);
      if (failed.length)
        return `Couldn't update the tcon-tasks skill in ${failed.map((f) => f.configDir).join(", ")}: ${failed[0].error}`;
      return updated ? `Updated the tcon-tasks skill to ${report.appVersion} (${plural(updated, "location")}).` : "";
    } catch (e) {
      set({ error: String(e) });
      return `Couldn't update the tcon-tasks skill: ${e}`;
    } finally {
      set({ checking: false });
      void get().check();
    }
  },

  async repairLinks() {
    const backups: string[] = [];
    for (const [dir, issues] of Object.entries(get().links)) {
      if (issues.length) backups.push(...(await api.accountRepairLinks(dir)));
    }
    await get().updateAll(keepSkillInstalled());
    return backups;
  },

  async removeOrphan(dir) {
    await api.accountRemoveOrphan(dir, accountDirs());
    await get().check();
  },
}));

/** Something the user should act on: an old (or, when kept installed, missing) skill copy, or broken account links. */
export function integrationNeedsAttention(s: Pick<IntegrationState, "skills" | "links">): boolean {
  const keep = keepSkillInstalled();
  return (
    s.skills.some((x) => x.state === "outdated" || (keep && x.state === "missing") || !!x.error) ||
    Object.values(s.links).some((l) => l.length > 0)
  );
}

/** On launch (and so after every app update): bring the skill up to date in every account. */
export async function syncIntegrationOnStart(notify: (text: string, error?: boolean) => void) {
  const msg = await useIntegration.getState().updateAll(keepSkillInstalled());
  if (msg) notify(msg, msg.startsWith("Couldn't"));
}
