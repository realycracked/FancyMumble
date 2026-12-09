import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Box, Button, Typography } from "@mui/material";
import { openUrl } from "@tauri-apps/plugin-opener";
import { HOST_GUIDE_URL, errorText, statusText, type GroupText } from "@core/features/group/groupMessages";
import type { ElectionStatus, GroupCommandError } from "@core/features/group/groupTypes";
import { NEBULA_MONO } from "../../../tokens";
import { Stack } from "../../primitives";
import { Banner, Field } from "../controls";

/**
 * Loosely-typed translate for keys only known at runtime (error and status
 * codes), as `AccountSettings` does: the typed overloads cannot be checked
 * against a key built from a code.
 */
export type DynamicT = (key: string, options?: Record<string, unknown>) => string;

/** Translate a {@link GroupText}. */
export function say(t: DynamicT, text: GroupText): string {
  return t(text.key, text.params);
}

/** The host guide, in the browser. */
export function openHostGuide(): void {
  void openUrl(HOST_GUIDE_URL).catch(() => undefined);
}

/** The button under a message that the host guide explains. */
export function GuideButton() {
  const { t } = useTranslation("nebulaSettings");
  return (
    <Button size="small" variant="outlined" sx={{ mt: "8px" }} onClick={openHostGuide}>
      {t("group.actions.guide")}
    </Button>
  );
}

/** A failed command, in plain words, with the guide where it helps. */
export function GroupErrorBanner({ error }: Readonly<{ error: GroupCommandError }>) {
  const { t } = useTranslation("nebulaSettings");
  const text = errorText(error);
  return (
    <Banner tone="danger">
      <Box component="span" sx={{ display: "block" }}>
        {say(t as unknown as DynamicT, text)}
      </Box>
      {text.showGuide && <GuideButton />}
    </Banner>
  );
}

/** The live status line, and why automatic hosting failed if it did. */
export function StatusBanner({ status }: Readonly<{ status: ElectionStatus }>) {
  const { t } = useTranslation("nebulaSettings");
  const tx = t as unknown as DynamicT;
  const text = statusText(status);
  return (
    <>
      <Banner tone={text.tone} title={t("group.status.title")}>
        <Box component="span" data-testid="group-status">
          {say(tx, text)}
        </Box>
        {text.showGuide && <GuideButton />}
      </Banner>
      {status.error && <GroupErrorBanner error={status.error} />}
    </>
  );
}

/**
 * This computer's host ID: what a friend creating the group needs to put it
 * in the host list. Not a secret - it is the hash of a certificate this
 * computer shows every server it joins.
 */
export function MyHostId({ certSha256 }: Readonly<{ certSha256: string | null }>) {
  const { t } = useTranslation("nebulaSettings");
  const [copied, setCopied] = useState(false);
  const copy = () => {
    if (!certSha256) return;
    void navigator.clipboard
      ?.writeText(certSha256)
      .then(() => setCopied(true))
      .catch(() => undefined);
  };
  return (
    <Field label={t("group.myId.title")} sx={{ mb: "14px" }}>
      <Typography sx={(theme) => ({ mt: "-3px", mb: "7px", fontSize: 11.5, color: theme.palette.nebula.muted })}>
        {t("group.myId.hint")}
      </Typography>
      {certSha256 ? (
        <Stack direction="row" alignItems="center" gap={1}>
          <Typography
            data-testid="group-my-id"
            sx={{ flex: 1, minWidth: 0, fontFamily: NEBULA_MONO, fontSize: 11.5, wordBreak: "break-all" }}
          >
            {certSha256}
          </Typography>
          <Button size="small" variant="outlined" onClick={copy} sx={{ flex: "none" }}>
            {copied ? t("group.myId.copied") : t("group.myId.copy")}
          </Button>
        </Stack>
      ) : (
        <Typography sx={{ fontSize: 12 }}>{t("group.myId.none")}</Typography>
      )}
    </Field>
  );
}

/** A secret of the group, never shown: only that it exists. */
export function MaskedSecret({ label }: Readonly<{ label: string }>) {
  const { t } = useTranslation("nebulaSettings");
  return (
    <Stack direction="row" gap={1} sx={{ fontSize: 12.5, mb: "6px" }}>
      <Typography sx={{ fontSize: 12.5, fontWeight: 600 }}>{label}</Typography>
      <Typography sx={(theme) => ({ fontSize: 12.5, color: theme.palette.nebula.muted })}>
        •••••••• ({t("group.present.masked")})
      </Typography>
    </Stack>
  );
}
