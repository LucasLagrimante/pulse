// Popup "GitHub" da Dock: PRs, revisões, CI e issues lidos pelo `gh` do usuário
// (src-tauri/src/github_activity.rs). Só leitura: cada linha abre no navegador.
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Bell,
  CircleCheck,
  CircleDashed,
  CircleDot,
  CircleX,
  GitBranch,
  GitPullRequest,
  GitPullRequestDraft,
  RefreshCw,
} from "lucide-react";
import { type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { quantia } from "./appShared";
import "./ShellGithubPanel.css";

export type GithubChecks = "success" | "failure" | "pending";
export type GithubReview = "approved" | "changesRequested" | "reviewRequired";

export type GithubItem = {
  number: number;
  title: string;
  url: string;
  repository: string;
  author: string | null;
  updatedAt: string | null;
  isDraft: boolean;
  conflicting: boolean;
  review: GithubReview | null;
  checks: GithubChecks | null;
};

export type GithubList = { total: number; items: GithubItem[] };
export type GithubBranch = { repository: string; branch: string; url: string; checks: GithubChecks };

export type GithubSnapshot = {
  status: "loading" | "ready" | "ghMissing" | "signedOut" | "error";
  activity: {
    login: string;
    myPrs: GithubList;
    reviewRequests: GithubList;
    ownedPrs: GithubList;
    issues: GithubList;
    branches: GithubBranch[];
    notifications: number | null;
    notificationsCapped: boolean;
  } | null;
  sampledAtUnixMs: number | null;
  reason: string | null;
};

const VISIBLE_ITEMS = 5;

/** "agora", "há 12 min", "há 3 h" ou "há 5 d"; data inválida vira `null`. */
export function formatAge(at: string | number | null, now = Date.now()): string | null {
  if (at == null) return null;
  const ms = typeof at === "number" ? at : Date.parse(at);
  if (!Number.isFinite(ms)) return null;
  const minutes = Math.floor(Math.max(0, now - ms) / 60_000);
  if (minutes < 1) return "agora";
  if (minutes < 60) return `há ${minutes} min`;
  if (minutes < 24 * 60) return `há ${Math.floor(minutes / 60)} h`;
  return `há ${Math.floor(minutes / (24 * 60))} d`;
}

export type GithubBadge = { label: string; tone: "danger" | "warning" | "success" | "muted" };

/** O que falta para a PR andar, do mais grave ao informativo. */
export function pullRequestBadges(item: GithubItem): GithubBadge[] {
  const badges: GithubBadge[] = [];
  if (item.conflicting) badges.push({ label: "conflito", tone: "danger" });
  if (item.checks === "failure") badges.push({ label: "CI falhou", tone: "danger" });
  if (item.review === "changesRequested") badges.push({ label: "mudanças pedidas", tone: "danger" });
  if (item.checks === "pending") badges.push({ label: "CI rodando", tone: "warning" });
  if (item.isDraft) badges.push({ label: "rascunho", tone: "muted" });
  if (item.review === "approved") badges.push({ label: "aprovada", tone: "success" });
  return badges;
}

/** Resumo do CI dos branches principais que têm CI; sem nenhum, não há o que afirmar. */
export function branchesSummary(branches: readonly GithubBranch[]): string | null {
  if (branches.length === 0) return null;
  const failing = branches.filter(b => b.checks === "failure").length;
  const pending = branches.filter(b => b.checks === "pending").length;
  if (failing > 0) return quantia(failing, "branch principal com falha", "branches principais com falha");
  if (pending > 0) return quantia(pending, "branch principal com CI rodando", "branches principais com CI rodando");
  return `CI em dia em ${quantia(branches.length, "repositório recente", "repositórios recentes")}`;
}

function StatusIcon({ item, issue }: { item: GithubItem; issue: boolean }) {
  if (issue) return <CircleDot size={13} aria-hidden="true" />;
  if (item.checks === "failure") return <CircleX size={13} aria-hidden="true" className="is-danger" />;
  if (item.checks === "pending") return <CircleDashed size={13} aria-hidden="true" className="is-warning" />;
  if (item.checks === "success") return <CircleCheck size={13} aria-hidden="true" className="is-success" />;
  return item.isDraft ? (
    <GitPullRequestDraft size={13} aria-hidden="true" />
  ) : (
    <GitPullRequest size={13} aria-hidden="true" />
  );
}

type SectionProps = {
  title: string;
  list: GithubList;
  /** Frase quando a lista está vazia; sem ela, a seção some. */
  empty?: string;
  allUrl: string;
  showAuthor?: boolean;
  issue?: boolean;
  open: (url: string) => void;
};

function Section({ title, list, empty, allUrl, showAuthor = false, issue = false, open }: SectionProps) {
  if (list.total === 0 && !empty) return null;
  const visible = list.items.slice(0, VISIBLE_ITEMS);
  return (
    <section aria-label={title}>
      <div className="flyout-section-title">
        <span>{title.toLocaleUpperCase("pt-BR")}</span>
        <small>{list.total}</small>
      </div>
      {list.total === 0 ? (
        <p className="shell-github-muted">{empty}</p>
      ) : (
        <ul className="shell-github-list">
          {visible.map(item => {
            const meta = [`${item.repository} #${item.number}`, showAuthor ? item.author : null, formatAge(item.updatedAt)];
            return (
              <li key={item.url}>
                <button type="button" className="shell-github-row" title={item.title} onClick={() => open(item.url)}>
                  <StatusIcon item={item} issue={issue} />
                  <span className="shell-github-body">
                    <span className="shell-github-text">{item.title}</span>
                    <small>{meta.filter(Boolean).join(" · ")}</small>
                    {!issue && pullRequestBadges(item).length > 0 && (
                      <span className="shell-github-badges">
                        {pullRequestBadges(item).map(badge => (
                          <em key={badge.label} className={`is-${badge.tone}`}>
                            {badge.label}
                          </em>
                        ))}
                      </span>
                    )}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {list.total > visible.length && (
        <button type="button" className="shell-github-link" onClick={() => open(allUrl)}>
          Ver todas ({list.total})
        </button>
      )}
    </section>
  );
}

const searchUrl = (kind: "pulls" | "issues", query: string) =>
  `https://github.com/${kind}?q=${encodeURIComponent(query)}`;

function Unavailable({ snapshot }: { snapshot: GithubSnapshot }) {
  let body: ReactNode;
  switch (snapshot.status) {
    case "ghMissing":
      body = (
        <>
          O GitHub CLI não foi encontrado. Instale o <code>gh</code> (cli.github.com) e entre com{" "}
          <code>gh auth login</code>.
        </>
      );
      break;
    case "signedOut":
      body = (
        <>
          O <code>gh</code> não está conectado. Rode <code>gh auth login</code> no terminal e atualize aqui.
        </>
      );
      break;
    default:
      body = <>GitHub indisponível: {snapshot.reason ?? "sem detalhes do erro."}</>;
  }
  return (
    <p className="shell-github-muted" role="status">
      {body}
    </p>
  );
}

export function ShellGithubPanel({ isForeground }: { isForeground: boolean | null }) {
  const [snapshot, setSnapshot] = useState<GithubSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const disposed = useRef(false);

  const load = useCallback((mode: "cached" | "stale" | "force") => {
    return invoke<GithubSnapshot | null>("get_github_activity", { mode }).then(next => {
      if (!disposed.current && next) setSnapshot(next);
    });
  }, []);

  const refresh = useCallback(
    (mode: "stale" | "force") => {
      setLoading(true);
      setMessage(null);
      load(mode)
        .catch((error: unknown) => {
          if (!disposed.current) setMessage(typeof error === "string" ? error : "Não foi possível ler o GitHub.");
        })
        .finally(() => {
          if (!disposed.current) setLoading(false);
        });
    },
    [load],
  );

  // Mostra a última leitura na hora e relê se ela estiver velha.
  useEffect(() => {
    disposed.current = false;
    if (isForeground !== false) {
      load("cached")
        .catch(() => undefined)
        .finally(() => {
          if (!disposed.current) refresh("stale");
        });
    }
    return () => {
      disposed.current = true;
    };
  }, [isForeground, load, refresh]);

  const open = (url: string) => {
    // Os links vêm da resposta do GitHub: só abre o próprio GitHub.
    if (!url.startsWith("https://github.com/")) return;
    setMessage(null);
    Promise.resolve(openUrl(url))
      .then(() => invoke("shell_topbar_hide_popup"))
      .catch(() => {
        if (!disposed.current) setMessage("Não foi possível abrir o navegador.");
      });
  };

  const activity = snapshot?.activity ?? null;
  const age = formatAge(snapshot?.sampledAtUnixMs ?? null);
  const ci = activity ? branchesSummary(activity.branches) : null;
  const unhealthy = activity?.branches.filter(b => b.checks !== "success") ?? [];

  return (
    <div className="shell-github">
      <div className="shell-github-head">
        <span>
          {activity ? `@${activity.login}` : "GitHub"}
          {age && <small> · lido {age}</small>}
        </span>
        <button
          type="button"
          className="shell-github-refresh"
          title="Atualizar"
          aria-label="Atualizar GitHub"
          disabled={loading}
          onClick={() => refresh("force")}
        >
          <RefreshCw size={13} aria-hidden="true" className={loading ? "is-spinning" : undefined} />
        </button>
      </div>

      {!activity &&
        (snapshot == null || snapshot.status === "loading" ? (
          <p className="shell-github-muted" role="status">
            {loading || !message ? "Lendo o GitHub…" : "Sem leitura."}
          </p>
        ) : (
          <Unavailable snapshot={snapshot} />
        ))}

      {activity && (
        <>
          {snapshot?.reason && (
            <p className="shell-github-warning" role="status">
              {snapshot.status === "error" ? `Leitura desatualizada: ${snapshot.reason}` : snapshot.reason}
            </p>
          )}
          <Section
            title="Revisão pedida a você"
            list={activity.reviewRequests}
            empty="Nenhuma revisão esperando você."
            allUrl="https://github.com/pulls/review-requested"
            showAuthor
            open={open}
          />
          <Section
            title="Suas PRs abertas"
            list={activity.myPrs}
            empty="Nenhuma PR sua aberta."
            allUrl="https://github.com/pulls"
            open={open}
          />
          {ci && (
            <section aria-label="CI dos branches principais">
              <div className="flyout-section-title">
                <span>CI DOS BRANCHES PRINCIPAIS</span>
              </div>
              <p className="shell-github-muted">{ci}</p>
              {unhealthy.length > 0 && (
                <ul className="shell-github-list">
                  {unhealthy.map(branch => (
                    <li key={branch.url}>
                      <button type="button" className="shell-github-row" onClick={() => open(branch.url)}>
                        <GitBranch
                          size={13}
                          aria-hidden="true"
                          className={branch.checks === "failure" ? "is-danger" : "is-warning"}
                        />
                        <span className="shell-github-body">
                          <span className="shell-github-text">{branch.repository}</span>
                          <small>
                            {branch.branch} · {branch.checks === "failure" ? "CI falhou" : "CI rodando"}
                          </small>
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </section>
          )}
          <Section
            title="Issues atribuídas a você"
            list={activity.issues}
            allUrl="https://github.com/issues/assigned"
            issue
            open={open}
          />
          <Section
            title="Outras PRs nos seus repositórios"
            list={activity.ownedPrs}
            allUrl={searchUrl("pulls", "is:pr is:open user:@me -author:@me archived:false")}
            showAuthor
            open={open}
          />
          <button type="button" className="shell-github-footer" onClick={() => open("https://github.com/notifications")}>
            <Bell size={13} aria-hidden="true" />
            {activity.notifications == null
              ? "Notificações: contagem indisponível para este login"
              : activity.notificationsCapped
                ? `${activity.notifications}+ notificações não lidas`
                : quantia(
                    activity.notifications,
                    "notificação não lida",
                    "notificações não lidas",
                    "Nenhuma notificação não lida",
                  )}
          </button>
        </>
      )}

      {message && (
        <p className="shell-github-warning" role="alert">
          {message}
        </p>
      )}
    </div>
  );
}
