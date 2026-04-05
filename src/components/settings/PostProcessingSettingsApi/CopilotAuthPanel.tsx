import React from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { toast } from "sonner";
import { useTranslation } from "react-i18next";
import { Alert } from "../../ui/Alert";
import { Button } from "../../ui/Button";
import { useSettings } from "@/hooks/useSettings";

const COPILOT_PROVIDER_ID = "github_copilot";

type AuthPhase = "idle" | "pending" | "failed" | "success";

type CopilotAuthPanelProps = {
  isAuthenticated: boolean;
};

export const CopilotAuthPanel: React.FC<CopilotAuthPanelProps> = React.memo(
  ({ isAuthenticated }) => {
    const { t } = useTranslation();
    const {
      isUpdating,
      startGithubCopilotDeviceLogin,
      pollGithubCopilotDeviceLogin,
      disconnectGithubCopilot,
      fetchPostProcessModels,
    } = useSettings();

    const [phase, setPhase] = React.useState<AuthPhase>("idle");
    const [userCode, setUserCode] = React.useState("");
    const [deviceCode, setDeviceCode] = React.useState("");
    const [verificationUri, setVerificationUri] = React.useState("");
    const [secondsRemaining, setSecondsRemaining] = React.useState<number | null>(
      null,
    );
    const [lastErrorCode, setLastErrorCode] = React.useState<string | null>(null);

    const pollTimeoutRef = React.useRef<ReturnType<typeof setTimeout> | null>(
      null,
    );

    const clearPollTimer = React.useCallback(() => {
      if (pollTimeoutRef.current) {
        clearTimeout(pollTimeoutRef.current);
        pollTimeoutRef.current = null;
      }
    }, []);

    const resetAuthSession = React.useCallback(() => {
      clearPollTimer();
      setUserCode("");
      setDeviceCode("");
      setVerificationUri("");
      setSecondsRemaining(null);
    }, [clearPollTimer]);

    const schedulePoll = React.useCallback(
      (nextIntervalSeconds: number, currentDeviceCode: string) => {
        clearPollTimer();
        pollTimeoutRef.current = setTimeout(async () => {
          const response = await pollGithubCopilotDeviceLogin(
            currentDeviceCode,
            nextIntervalSeconds,
          );

          if (!response) {
            setPhase("failed");
            setLastErrorCode("poll_failed");
            return;
          }

          switch (response.status) {
            case "pending": {
              setPhase("pending");
              schedulePoll(response.interval_seconds, currentDeviceCode);
              break;
            }
            case "slow_down": {
              setPhase("pending");
              schedulePoll(response.interval_seconds, currentDeviceCode);
              break;
            }
            case "success": {
              setPhase("success");
              resetAuthSession();
              await fetchPostProcessModels(COPILOT_PROVIDER_ID);
              break;
            }
            case "failed": {
              setPhase("failed");
              setLastErrorCode(response.error || "unknown_error");
              clearPollTimer();
              break;
            }
          }
        }, nextIntervalSeconds * 1000);
      },
      [
        clearPollTimer,
        fetchPostProcessModels,
        pollGithubCopilotDeviceLogin,
        resetAuthSession,
      ],
    );

    const handleStartLogin = React.useCallback(async () => {
      setLastErrorCode(null);
      const login = await startGithubCopilotDeviceLogin();

      if (!login) {
        setPhase("failed");
        setLastErrorCode("start_failed");
        return;
      }

      const url = login.verification_uri_complete || login.verification_uri;

      setPhase("pending");
      setUserCode(login.user_code);
      setDeviceCode(login.device_code);
      setVerificationUri(url);
      setSecondsRemaining(login.expires_in);

      void openUrl(url).catch((error) => {
        console.error("Failed to open Copilot verification URL:", error);
      });

      schedulePoll(login.interval_seconds, login.device_code);
    }, [schedulePoll, startGithubCopilotDeviceLogin]);

    const handleDisconnect = React.useCallback(async () => {
      await disconnectGithubCopilot();
      setPhase("idle");
      setLastErrorCode(null);
      resetAuthSession();
    }, [disconnectGithubCopilot, resetAuthSession]);

    const handleCancelFlow = React.useCallback(() => {
      setPhase("idle");
      setLastErrorCode(null);
      resetAuthSession();
    }, [resetAuthSession]);

    const handleOpenVerification = React.useCallback(() => {
      if (!verificationUri) return;
      void openUrl(verificationUri).catch((error) => {
        console.error("Failed to open Copilot verification URL:", error);
      });
    }, [verificationUri]);

    const handleCopyCode = React.useCallback(async () => {
      if (!userCode) return;
      try {
        await navigator.clipboard.writeText(userCode);
        toast.success(t("settings.postProcessing.api.githubCopilot.copiedCode"));
      } catch (error) {
        console.error("Failed to copy GitHub device code:", error);
        toast.error(t("settings.postProcessing.api.githubCopilot.copyFailed"));
      }
    }, [t, userCode]);

    React.useEffect(() => {
      if (phase !== "pending" || secondsRemaining == null) return;

      const timer = setInterval(() => {
        setSecondsRemaining((current) => {
          if (current == null) return current;
          if (current <= 1) {
            clearPollTimer();
            setPhase("failed");
            setLastErrorCode("expired_token");
            return 0;
          }
          return current - 1;
        });
      }, 1000);

      return () => clearInterval(timer);
    }, [clearPollTimer, phase, secondsRemaining]);

    React.useEffect(() => {
      if (!isAuthenticated) return;
      setPhase("success");
      setLastErrorCode(null);
      resetAuthSession();
    }, [isAuthenticated, resetAuthSession]);

    React.useEffect(() => {
      return () => {
        clearPollTimer();
      };
    }, [clearPollTimer]);

    const isStarting = isUpdating("github_copilot_auth:start");
    const isPolling = isUpdating("github_copilot_auth:poll");
    const isDisconnecting = isUpdating("github_copilot_auth:disconnect");

    const errorKey = lastErrorCode
      ? `settings.postProcessing.api.githubCopilot.errors.${lastErrorCode}`
      : "settings.postProcessing.api.githubCopilot.errors.unknown_error";

    return (
      <div className="w-full space-y-3">
        <p className="text-sm text-mid-gray">
          {t("settings.postProcessing.api.githubCopilot.description")}
        </p>

        {isAuthenticated ? (
          <Alert variant="success" contained>
            {t("settings.postProcessing.api.githubCopilot.connected")}
          </Alert>
        ) : null}

        {phase === "pending" ? (
          <div className="rounded-lg border border-mid-gray/20 bg-mid-gray/5 p-3 space-y-3">
            <p className="text-sm">
              {t("settings.postProcessing.api.githubCopilot.enterCodePrompt")}
            </p>
            <div className="font-mono text-base tracking-widest rounded-md bg-background px-3 py-2 border border-mid-gray/20">
              {userCode}
            </div>
            {secondsRemaining != null ? (
              <p className="text-xs text-mid-gray">
                {t("settings.postProcessing.api.githubCopilot.expiresIn", {
                  seconds: secondsRemaining,
                })}
              </p>
            ) : null}
            <div className="flex items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                onClick={handleOpenVerification}
              >
                {t("settings.postProcessing.api.githubCopilot.openVerification")}
              </Button>
              <Button variant="secondary" size="sm" onClick={handleCopyCode}>
                {t("settings.postProcessing.api.githubCopilot.copyCode")}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={handleCancelFlow}
                disabled={isPolling}
              >
                {t("settings.postProcessing.api.githubCopilot.cancel")}
              </Button>
            </div>
          </div>
        ) : null}

        {phase === "failed" ? (
          <Alert variant="warning" contained>
            {t(errorKey, {
              defaultValue: t(
                "settings.postProcessing.api.githubCopilot.errors.unknown_error",
              ),
            })}
          </Alert>
        ) : null}

        <div className="flex items-center gap-2">
          {!isAuthenticated ? (
            <Button
              variant="primary"
              size="sm"
              onClick={handleStartLogin}
              disabled={isStarting || isPolling || phase === "pending"}
            >
              {t("settings.postProcessing.api.githubCopilot.signIn")}
            </Button>
          ) : null}

          {isAuthenticated ? (
            <Button
              variant="secondary"
              size="sm"
              onClick={handleDisconnect}
              disabled={isDisconnecting}
            >
              {t("settings.postProcessing.api.githubCopilot.disconnect")}
            </Button>
          ) : null}
        </div>

        <p className="text-xs text-mid-gray/80">
          {t("settings.postProcessing.api.githubCopilot.modelSelectionHint")}
        </p>
      </div>
    );
  },
);

CopilotAuthPanel.displayName = "CopilotAuthPanel";
