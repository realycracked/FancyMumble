import { useTranslation } from "react-i18next";
import { useAppStore } from "@core/store";
import { Modal } from "../elements/Modal";
import styles from "./ServerTrustDialog.module.css";

/**
 * Asks whether to trust a server whose TLS certificate is unknown or changed.
 *
 * Mounted once at the app root and driven by `serverTrustPrompt` in the store,
 * so it appears over whichever page the refused connect left the user on. A
 * first contact is information; a changed certificate is a warning, and the
 * button that accepts it says that it replaces the old one.
 */
export default function ServerTrustDialog() {
  const { t } = useTranslation(["server", "common"]);
  const prompt = useAppStore((s) => s.serverTrustPrompt);
  const trust = useAppStore((s) => s.trustServerAndReconnect);
  const dismiss = useAppStore((s) => s.dismissServerTrustPrompt);

  if (!prompt) return null;
  const changed = prompt.problem.kind === "changed";
  const title = changed ? t("serverTrust.titleChanged") : t("serverTrust.titleUnknown");

  return (
    // Neither Escape nor a stray click outside answers a security question.
    <Modal onClose={dismiss} closeOnEsc={false} closeOnOverlayClick={false} zIndex={210}>
      <div
        className={styles.dialog}
        role="alertdialog"
        aria-modal="true"
        aria-label={title}
        data-testid="server-trust-dialog"
      >
        <h2 className={changed ? `${styles.title} ${styles.titleDanger}` : styles.title}>{title}</h2>
        <div className={styles.body}>
          <p className={changed ? `${styles.notice} ${styles.danger}` : `${styles.notice} ${styles.info}`}>
            {changed ? t("serverTrust.explainChanged") : t("serverTrust.explainUnknown")}
          </p>
          <span className={styles.label}>{t("serverTrust.server")}</span>
          <p className={styles.value}>
            {prompt.host}:{prompt.port}
          </p>
          {prompt.problem.kind === "changed" && (
            <>
              <span className={styles.label}>{t("serverTrust.remembered")}</span>
              <p className={`${styles.value} ${styles.fingerprint} ${styles.old}`}>
                {prompt.problem.expected}
              </p>
            </>
          )}
          <span className={styles.label}>{t("serverTrust.presented")}</span>
          <p className={`${styles.value} ${styles.fingerprint}`}>{prompt.problem.fingerprint}</p>
        </div>
        <div className={styles.actions}>
          {/* Cancel first and focused: the safe answer is the default one. */}
          <button className={styles.cancelBtn} type="button" onClick={dismiss} autoFocus>
            {t("common:actions.cancel")}
          </button>
          <button
            className={changed ? `${styles.trustBtn} ${styles.trustBtnDanger}` : styles.trustBtn}
            type="button"
            data-testid="server-trust-accept"
            onClick={() => void trust()}
          >
            {changed ? t("serverTrust.replace") : t("serverTrust.trust")}
          </button>
        </div>
      </div>
    </Modal>
  );
}
