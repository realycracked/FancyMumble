import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Box, Button, IconButton, TextField, Typography } from "@mui/material";
import { normalizeHostId } from "@core/features/group/groupMessages";
import type { GroupHost } from "@core/features/group/groupTypes";
import { ArrowUpIcon, CloseIcon } from "@ui/icons";
import { NEBULA_MONO, radius } from "../../../tokens";
import { Stack } from "../../primitives";
import { Banner, Field, TextRow } from "../controls";

/** What `group_create` takes. */
export interface GroupCreateInput {
  name: string;
  duckdnsDomain: string;
  duckdnsToken: string;
  hosts: GroupHost[];
}

/** One line of the host list: this computer, or a friend typed in. */
type HostRow = { kind: "me"; key: string } | { kind: "friend"; key: string; name: string; id: string };

let nextKey = 0;
const newKey = () => `ami-${++nextKey}`;

/** Move `rows[index]` by `step` (-1 up, +1 down), if it can go there. */
export function moveRow<T>(rows: readonly T[], index: number, step: -1 | 1): T[] {
  const target = index + step;
  if (target < 0 || target >= rows.length) return [...rows];
  const next = [...rows];
  [next[index], next[target]] = [next[target], next[index]];
  return next;
}

/**
 * The host list as `group_create` wants it, or null if a line is not filled
 * in properly. "Me" is this computer's identity under the name typed above.
 */
export function buildHosts(
  rows: readonly HostRow[],
  me: { name: string; certSha256: string | null },
): GroupHost[] | null {
  const hosts: GroupHost[] = [];
  for (const row of rows) {
    if (row.kind === "me") {
      if (!me.name.trim() || !me.certSha256) return null;
      hosts.push({ name: me.name.trim(), certSha256: me.certSha256 });
      continue;
    }
    const id = normalizeHostId(row.id);
    if (!row.name.trim() || !id) return null;
    hosts.push({ name: row.name.trim(), certSha256: id });
  }
  return hosts;
}

/**
 * « Créer le groupe »: the group's name, its DuckDNS name and token, and who
 * may host, in order. This computer is always in the list (as "me"), at the
 * top unless moved: whoever creates the group usually hosts it.
 *
 * The token is typed into a password box and never shown back: whoever holds
 * it can point the group's name anywhere.
 */
export function GroupCreateForm({
  username,
  myCertSha256,
  busy,
  onSubmit,
  onCancel,
}: Readonly<{
  username: string;
  myCertSha256: string | null;
  busy: boolean;
  onSubmit: (input: GroupCreateInput) => void;
  onCancel?: () => void;
}>) {
  const { t } = useTranslation("nebulaSettings");
  const [name, setName] = useState("");
  const [domain, setDomain] = useState("");
  const [token, setToken] = useState("");
  const [rows, setRows] = useState<HostRow[]>([{ kind: "me", key: "me" }]);
  const [invalid, setInvalid] = useState(false);

  const updateFriend = (key: string, patch: { name?: string; id?: string }) =>
    setRows((current) => current.map((row) => (row.key === key && row.kind === "friend" ? { ...row, ...patch } : row)));

  const submit = () => {
    const hosts = buildHosts(rows, { name: username, certSha256: myCertSha256 });
    if (!name.trim() || !domain.trim() || !token.trim() || !hosts) {
      setInvalid(true);
      return;
    }
    setInvalid(false);
    onSubmit({ name: name.trim(), duckdnsDomain: domain.trim(), duckdnsToken: token.trim(), hosts });
  };

  return (
    <Box>
      <TextRow label={t("group.form.name")} value={name} onChange={setName} />
      <TextRow
        label={t("group.form.subdomain")}
        hint={t("group.form.subdomainHint")}
        value={domain}
        onChange={setDomain}
        placeholder="exemple"
      />
      <TextRow label={t("group.form.token")} type="password" value={token} onChange={setToken} />

      <Field label={t("group.form.hosts")} sx={{ mb: "14px" }}>
        <Typography sx={(theme) => ({ mt: "-3px", mb: "7px", fontSize: 11.5, color: theme.palette.nebula.muted })}>
          {t("group.form.hostsHint")}
        </Typography>
        <Stack gap={0.75}>
          {rows.map((row, index) => (
            <Stack
              key={row.key}
              direction="row"
              alignItems="center"
              gap={0.75}
              sx={(theme) => ({
                px: "10px",
                py: "6px",
                borderRadius: radius("md"),
                border: `var(--nebula-line-width, 1px) solid ${theme.palette.nebula.line}`,
              })}
            >
              <Typography sx={{ flex: "none", width: 18, fontSize: 12, fontWeight: 600 }}>{index + 1}.</Typography>
              {row.kind === "me" ? (
                <Typography sx={{ flex: 1, minWidth: 0, fontSize: 12.5 }} noWrap>
                  {t("group.form.me", { name: username.trim() || "?" })}
                </Typography>
              ) : (
                <Stack direction="row" gap={0.75} sx={{ flex: 1, minWidth: 0 }}>
                  <TextField
                    size="small"
                    value={row.name}
                    placeholder={t("group.form.friendName")}
                    onChange={(event) => updateFriend(row.key, { name: event.target.value })}
                    slotProps={{ htmlInput: { "aria-label": t("group.form.friendName") } }}
                    sx={{ width: 140 }}
                  />
                  <TextField
                    size="small"
                    value={row.id}
                    placeholder={t("group.form.friendId")}
                    onChange={(event) => updateFriend(row.key, { id: event.target.value })}
                    error={row.id.trim() !== "" && normalizeHostId(row.id) === null}
                    slotProps={{
                      htmlInput: { "aria-label": t("group.form.friendId"), style: { fontFamily: NEBULA_MONO } },
                    }}
                    sx={{ flex: 1, minWidth: 0 }}
                  />
                </Stack>
              )}
              <IconButton
                size="small"
                aria-label={t("group.form.moveUp")}
                disabled={index === 0}
                onClick={() => setRows((current) => moveRow(current, index, -1))}
              >
                <ArrowUpIcon size={14} />
              </IconButton>
              <IconButton
                size="small"
                aria-label={t("group.form.moveDown")}
                disabled={index === rows.length - 1}
                onClick={() => setRows((current) => moveRow(current, index, 1))}
              >
                <Box component="span" sx={{ display: "inline-flex", transform: "rotate(180deg)" }}>
                  <ArrowUpIcon size={14} />
                </Box>
              </IconButton>
              {row.kind === "friend" && (
                <IconButton
                  size="small"
                  aria-label={t("group.form.remove")}
                  onClick={() => setRows((current) => current.filter((other) => other.key !== row.key))}
                >
                  <CloseIcon size={14} />
                </IconButton>
              )}
            </Stack>
          ))}
        </Stack>
        <Button
          size="small"
          sx={{ mt: "8px" }}
          onClick={() => setRows((current) => [...current, { kind: "friend", key: newKey(), name: "", id: "" }])}
        >
          {t("group.form.addFriend")}
        </Button>
      </Field>

      {invalid && (
        <Banner tone="warn">
          {t("group.form.required")}
          {rows.some((row) => row.kind === "friend" && normalizeHostId(row.id) === null) && (
            <Box component="span" sx={{ display: "block" }}>
              {t("group.form.friendIdInvalid")}
            </Box>
          )}
        </Banner>
      )}

      <Stack direction="row" gap={1} sx={{ mt: "14px" }}>
        <Button variant="contained" disabled={busy} onClick={submit}>
          {t("group.form.submit")}
        </Button>
        {onCancel && (
          <Button disabled={busy} onClick={onCancel}>
            {t("group.form.cancel")}
          </Button>
        )}
      </Stack>
    </Box>
  );
}
