import { useEffect, useState } from "react";
import { Tags } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { type UntaggedSummary, untaggedMessage } from "@/lib/topics";

/** `get_topic_settings`: whether confident topics are tagged, and why the model cannot run, if it cannot. */
interface TopicSettings {
  autoAssign: boolean;
  unavailable?: string | null;
}

/**
 * How cards get their topics: tagged when MergeMark is confident (or only
 * suggested), and suggestions for the cards of a library that have none.
 */
export function TopicsCard() {
  const [settings, setSettings] = useState<TopicSettings | null>(null);
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);

  useEffect(() => {
    invoke<TopicSettings>("get_topic_settings")
      .then(setSettings)
      .catch((err) => setSettings({ autoAssign: true, unavailable: String(err) }));
  }, []);

  useEffect(() => {
    const unlisten = listen<{ done: number; total: number }>("topic-suggestions-progress", (event) => setProgress(event.payload));
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  async function handleSuggest() {
    setRunning(true);
    setProgress(null);
    try {
      const summary = await invoke<UntaggedSummary>("suggest_topics_for_untagged");
      toast.success("Topics suggested", { description: untaggedMessage(summary), duration: 10000 });
      window.dispatchEvent(new CustomEvent("refresh-questions"));
    } catch (err) {
      toast.error("Could not suggest topics", { description: String(err) });
    } finally {
      setRunning(false);
      setProgress(null);
    }
  }

  async function handleAutoAssign(enabled: boolean) {
    setSettings((s) => s && { ...s, autoAssign: enabled });
    try {
      await invoke("set_topic_auto_assign", { enabled });
    } catch (err) {
      setSettings((s) => s && { ...s, autoAssign: !enabled });
      toast.error("Could not change the setting", { description: String(err) });
    }
  }

  return (
    <div className="flex flex-col gap-4 rounded-xl border border-border/70 bg-card p-6 shadow-xs">
      <div className="border-b border-border/60 pb-3">
        <h2 className="text-sm font-bold flex items-center gap-2 text-foreground">
          <Tags className="size-4 text-primary" />
          Topics
        </h2>
        <p className="text-xs text-muted-foreground mt-0.5">
          MergeMark gives each imported card topics from its subject's list below, with a model that runs on this computer and
          sends nothing anywhere. A topic it is confident of is tagged (only a topic with a description, in a subject of 6
          topics or more); otherwise the card suggests up to three, to accept or dismiss with a click. Your choices, and a
          description for each topic, help it suggest better. After changing a subject's topics, suggest again to refresh
          the cards that have none.
        </p>
        {settings?.unavailable && (
          <p className="text-xs text-amber-600 dark:text-amber-400 mt-2">
            The topic model could not be loaded, so cards get no topics; imports still work. ({settings.unavailable})
          </p>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-4">
        <Button
          variant="outline"
          className="gap-2 text-xs font-medium"
          onClick={handleSuggest}
          disabled={running || !settings || !!settings.unavailable}
        >
          <Tags className="size-3.5" />
          <span>
            {running
              ? progress && progress.total > 0
                ? `Suggesting… ${progress.done}/${progress.total} cards`
                : "Suggesting…"
              : "Suggest topics for untagged cards"}
          </span>
        </Button>
        <label className="flex items-center gap-2 text-xs text-foreground select-none cursor-pointer">
          <input
            type="checkbox"
            checked={settings?.autoAssign ?? true}
            disabled={!settings}
            onChange={(e) => handleAutoAssign(e.target.checked)}
            className="size-3.5 accent-primary"
          />
          Tag cards when MergeMark is confident (off: suggest only)
        </label>
      </div>
    </div>
  );
}
