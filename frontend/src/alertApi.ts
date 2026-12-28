import { send } from "./api";
import type { AlertSettings } from "./types";

export function saveAlertSettings(
  settings: AlertSettings,
  secrets: { token?: string; url?: string } = {},
) {
  return send<AlertSettings>(
    "api/alerts",
    {
      revision: settings.revision,
      enabled: settings.enabled,
      rules: settings.rules,
      telegram: {
        enabled: settings.telegram.enabled,
        chat_id: settings.telegram.chat_id,
        message_thread_id: settings.telegram.message_thread_id ?? null,
        token: secrets.token,
      },
      webhook: {
        enabled: settings.webhook.enabled,
        format: settings.webhook.format,
        url: secrets.url,
      },
    },
    "PUT",
  );
}
