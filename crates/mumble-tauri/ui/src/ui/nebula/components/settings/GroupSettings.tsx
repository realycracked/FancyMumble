import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Box, Button, Typography } from "@mui/material";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { autoHostEnabled, asGroupError, roleText } from "@core/features/group/groupMessages";
import {
  GROUP_STATUS_EVENT,
  type ElectionStatus,
  type GroupCommandError,
  type GroupOverview,
  type GroupSummary,
  type HostingStatus,
} from "@core/features/group/groupTypes";
import { getPreferences, updatePreferences } from "@core/preferencesStorage";
import { useAppStore } from "@core/store";
import { Stack } from "../primitives";
import { Banner, GroupRule, GroupTitle, PageTitle, SettingsCard, TextRow, ToggleCard } from "./controls";
import { GroupCreateForm, type GroupCreateInput } from "./group/GroupCreateForm";
import {
  GroupErrorBanner,
  GuideButton,
  MaskedSecret,
  MyHostId,
  StatusBanner,
  say,
  type DynamicT,
} from "./group/groupParts";

/** Where the app connects when it hosts (`commands/group/saved_server.rs`). */
const LOCAL_HOST = "127.0.0.1";
const MUMBLE_PORT = 64738;

/** `groupe.json` in the open / save dialogs. */
const fileFilter = (name: string) => [{ name, extensions: ["json"] }];

/**
 * « Groupe »: the friends' server, hosted by whoever launches the app
 * (`docs/HEBERGEMENT-AUTOMATIQUE.md`).
 *
 * Without a group: create one, or import the `groupe.json` a friend sent.
 * With one: its address, this computer's role, the automatic-hosting switch,
 * the live status the election publishes, and the buttons to host now or stop.
 *
 * The page never sees a secret. The backend keeps the DuckDNS token, the
 * server password and the key; exporting the file is done by the backend
 * too, behind its own save dialog, straight to the place the user picked.
 */
export function GroupSettings() {
  const { t } = useTranslation(["nebulaSettings", "common"]);
  const [hosting, setHosting] = useState<HostingStatus | null>(null);
  const [overview, setOverview] = useState<GroupOverview | null>(null);
  const [status, setStatus] = useState<ElectionStatus | null>(null);
  const [autoHostPref, setAutoHostPref] = useState<boolean | undefined>(undefined);
  const [username, setUsername] = useState("");
  const [error, setError] = useState<GroupCommandError | null>(null);
  const [notice, setNotice] = useState<"created" | "exported" | null>(null);
  const [busy, setBusy] = useState(false);
  const [changing, setChanging] = useState(false);
  const [creating, setCreating] = useState(false);

  const refresh = useCallback(async () => {
    const [nextHosting, nextOverview] = await Promise.all([
      invoke<HostingStatus>("hosting_status"),
      invoke<GroupOverview>("group_overview"),
    ]);
    setHosting(nextHosting);
    setOverview(nextOverview);
    setStatus(nextOverview.status);
    if (nextOverview.username) setUsername((current) => current || (nextOverview.username ?? ""));
  }, []);

  useEffect(() => {
    void refresh().catch((reason: unknown) => setError(asGroupError(reason)));
    void getPreferences()
      .then((prefs) => {
        setAutoHostPref(prefs.groupAutoHost);
        setUsername((current) => current || prefs.defaultUsername || "");
      })
      .catch(() => undefined);
  }, [refresh]);

  // The election runs in the background; follow it live.
  useEffect(() => {
    const unlisten = listen<ElectionStatus>(GROUP_STATUS_EVENT, (event) => {
      setStatus(event.payload);
      void invoke<HostingStatus>("hosting_status")
        .then(setHosting)
        .catch(() => undefined);
    });
    return () => {
      void unlisten.then((off) => off()).catch(() => undefined);
    };
  }, []);

  const run = useCallback(
    async (action: () => Promise<void>) => {
      setBusy(true);
      setError(null);
      setNotice(null);
      try {
        await action();
        await refresh();
      } catch (reason) {
        setError(asGroupError(reason));
      } finally {
        setBusy(false);
      }
    },
    [refresh],
  );

  const join = () => invoke("group_join", { username, certLabel: overview?.certLabel ?? null });

  const create = (input: GroupCreateInput) =>
    void run(async () => {
      await invoke("group_create", { ...input, replace: changing });
      await join();
      setChanging(false);
      setCreating(false);
      setNotice("created");
    });

  const importFile = () =>
    void run(async () => {
      const path = await open({ multiple: false, filters: fileFilter(t("group.noGroup.fileFilter")) });
      if (typeof path !== "string") return;
      await invoke("group_import", { path, replace: changing });
      await join();
      setChanging(false);
    });

  // The backend opens the save dialog itself: the page never picks where the
  // group's secrets are written, only the user does.
  const exportFile = () =>
    void run(async () => {
      const saved = await invoke<boolean>("group_export", { filterName: t("group.noGroup.fileFilter") });
      if (saved) setNotice("exported");
    });

  const hostNow = () => void run(() => invoke("group_host_now"));

  const stopHosting = () =>
    void run(async () => {
      // Leave our own server first, on purpose: otherwise its going away
      // reads as a lost connection and the app would try to dial it again.
      const store = useAppStore.getState();
      const local = store.sessions.find(
        (session) => session.host === LOCAL_HOST && session.port === MUMBLE_PORT && session.status !== "disconnected",
      );
      if (local) await store.disconnectSession(local.id);
      await invoke("group_stop_hosting");
    });

  const toggleAutoHost = () =>
    void run(async () => {
      const next = !autoHostEnabled(autoHostPref, overview?.rank ?? null);
      await updatePreferences({ groupAutoHost: next });
      setAutoHostPref(next);
      await invoke("group_election_restart");
    });

  const group = hosting?.group ?? null;
  const showSetup = !group || changing;

  return (
    <Box sx={{ maxWidth: 640 }}>
      <PageTitle title={t("group.title")} hint={t("group.hint")} />

      {error && <GroupErrorBanner error={error} />}
      {hosting?.groupError && !group && <GroupErrorBanner error={hosting.groupError} />}
      {notice === "exported" && <Banner tone="ok">{t("group.present.exported")}</Banner>}
      {notice === "created" && (
        <Banner tone="ok" title={t("group.created.title")}>
          <Box component="span" sx={{ display: "block" }}>
            {t("group.created.body")}
          </Box>
          <Button size="small" variant="contained" sx={{ mt: "8px" }} disabled={busy} onClick={exportFile}>
            {t("group.present.export")}
          </Button>
        </Banner>
      )}

      {hosting === null || overview === null ? (
        <Typography sx={{ mt: "14px", fontSize: 12 }}>{t("group.loading")}</Typography>
      ) : (
        <>
          {group && !changing && (
            <GroupPresent
              group={group}
              hosting={hosting}
              overview={overview}
              status={status ?? overview.status}
              autoHost={autoHostEnabled(autoHostPref, overview.rank)}
              username={username}
              busy={busy}
              onUsername={setUsername}
              onJoin={() =>
                void run(async () => {
                  await join();
                })
              }
              onToggleAutoHost={toggleAutoHost}
              onHostNow={hostNow}
              onStopHosting={stopHosting}
              onExport={exportFile}
              onChange={() => setChanging(true)}
            />
          )}
          {showSetup && (
            <Box sx={{ mt: "8px" }}>
              <TextRow
                label={t("group.username")}
                hint={t("group.usernameHint")}
                value={username}
                onChange={setUsername}
              />
              {changing && <Banner tone="warn">{t("group.present.changeHint")}</Banner>}
              <GroupTitle hint={t("group.noGroup.createHint")}>{t("group.noGroup.createTitle")}</GroupTitle>
              {creating ? (
                <GroupCreateForm
                  username={username}
                  myCertSha256={overview.certSha256}
                  busy={busy}
                  onSubmit={create}
                  onCancel={() => setCreating(false)}
                />
              ) : (
                <Button variant="contained" disabled={busy} onClick={() => setCreating(true)}>
                  {t("group.noGroup.createTitle")}
                </Button>
              )}
              <GroupTitle hint={t("group.noGroup.importHint")}>{t("group.noGroup.importTitle")}</GroupTitle>
              <Stack direction="row" gap={1}>
                <Button variant="outlined" disabled={busy || !username.trim()} onClick={importFile}>
                  {t("group.noGroup.importButton")}
                </Button>
                {changing && (
                  <Button disabled={busy} onClick={() => setChanging(false)}>
                    {t("group.form.cancel")}
                  </Button>
                )}
              </Stack>
            </Box>
          )}
          <GroupRule />
          <MyHostId certSha256={overview.certSha256} />
        </>
      )}
    </Box>
  );
}

/** The group this computer belongs to, and what it is doing for it. */
function GroupPresent({
  group,
  hosting,
  overview,
  status,
  autoHost,
  username,
  busy,
  onUsername,
  onJoin,
  onToggleAutoHost,
  onHostNow,
  onStopHosting,
  onExport,
  onChange,
}: Readonly<{
  group: GroupSummary;
  hosting: HostingStatus;
  overview: GroupOverview;
  status: ElectionStatus;
  autoHost: boolean;
  username: string;
  busy: boolean;
  onUsername: (name: string) => void;
  onJoin: () => void;
  onToggleAutoHost: () => void;
  onHostNow: () => void;
  onStopHosting: () => void;
  onExport: () => void;
  onChange: () => void;
}>) {
  const { t } = useTranslation("nebulaSettings");
  const tx = t as unknown as DynamicT;
  const isHost = overview.rank !== null;

  return (
    <>
      <SettingsCard>
        <Typography sx={{ fontSize: 15, fontWeight: 600, mb: "8px" }} data-testid="group-name">
          {group.name}
        </Typography>
        <InfoLine label={t("group.present.address")} value={group.hostname} />
        <InfoLine label={t("group.present.role")} value={say(tx, roleText(overview.rank))} />
        <MaskedSecret label={t("group.present.password")} />
        <MaskedSecret label={t("group.present.token")} />
        <InfoLine
          label={t("group.present.hosts")}
          value={group.hosts
            .map((host) =>
              host.certSha256 === overview.certSha256 ? t("group.form.me", { name: host.name }) : host.name,
            )
            .join(", ")}
        />
      </SettingsCard>

      {!overview.joined && (
        <>
          <GroupTitle hint={t("group.present.joinHint")}>{t("group.present.joinTitle")}</GroupTitle>
          <TextRow label={t("group.username")} value={username} onChange={onUsername} />
          <Button variant="contained" disabled={busy || !username.trim()} onClick={onJoin}>
            {t("group.actions.join")}
          </Button>
        </>
      )}

      <StatusBanner status={status} />
      {isHost && !hosting.serverFound && (
        <Banner tone="warn">
          <Box component="span" sx={{ display: "block" }}>
            {t("group.errors.server_not_found")}
          </Box>
          <GuideButton />
        </Banner>
      )}

      <ToggleCard
        sx={{ mt: "14px" }}
        title={t("group.autoHost.title")}
        hint={isHost ? t("group.autoHost.hint") : t("group.autoHost.memberHint")}
        checked={autoHost}
        disabled={!isHost || busy}
        onChange={onToggleAutoHost}
      />

      <Stack direction="row" gap={1} flexWrap="wrap" sx={{ mt: "14px" }}>
        {hosting.hosting ? (
          <Button variant="outlined" color="error" disabled={busy} onClick={onStopHosting}>
            {t("group.actions.stopHosting")}
          </Button>
        ) : (
          <Button
            variant="contained"
            disabled={busy || status.phase === "other_host" || status.phase === "starting"}
            onClick={onHostNow}
          >
            {t("group.actions.hostNow")}
          </Button>
        )}
        <Button variant="outlined" disabled={busy} onClick={onExport}>
          {t("group.present.export")}
        </Button>
        <Button disabled={busy || hosting.hosting} onClick={onChange}>
          {t("group.present.change")}
        </Button>
      </Stack>
      <Typography sx={(theme) => ({ mt: "6px", fontSize: 11, color: theme.palette.nebula.muted })}>
        {t("group.present.exportHint")}
      </Typography>
    </>
  );
}

function InfoLine({ label, value }: Readonly<{ label: string; value: string }>) {
  return (
    <Stack direction="row" gap={1} sx={{ mb: "6px" }}>
      <Typography sx={{ flex: "none", fontSize: 12.5, fontWeight: 600 }}>{label}</Typography>
      <Typography sx={{ fontSize: 12.5, wordBreak: "break-word" }}>{value}</Typography>
    </Stack>
  );
}
