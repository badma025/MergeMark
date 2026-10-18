import { useState, useCallback, useRef, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { toast } from "sonner";
import { UploadCloud, FileText, Loader2, AlertTriangle, CheckCircle2 } from "lucide-react";
import { cn } from "@/lib/utils";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { useTaxonomy } from "@/lib/TaxonomyContext";
import { batchSummary, importablePaths, paperNameOf, type PaperResult } from "@/lib/import-batch";
import { importTopicsLine } from "@/lib/topics";

export interface Quarantine { scope: string; page?: number; questionNumber?: number; reason: string }
export interface TimingEntry {
  stage: string;
  operation: string;
  page?: number;
  questionNumber?: number;
  milliseconds: number;
}
export interface ImportReport {
  paperName: string;
  kind: string;
  pagesTotal: number;
  questionsExpected: number;
  questionsExtracted: number;
  questionsSkipped: number;
  marksChecksumOk: boolean | null;
  quarantined: Quarantine[];
  deterministic?: number;
  recovered?: number;
  pagesNotTranscribed?: number[];
  figuresDetected?: number;
  cropRejections: number;
  diagramsSaved: number;
  diagramsDeduped: number;
  anomalies: string[];
  timings: TimingEntry[];
  totalElapsedMs?: number;
  /** Cards given a topic, and cards given suggestions, by the topic model */
  topicsAssigned?: number;
  topicsSuggested?: number;
  /** Why the cards got no topics: the subject has none, or the model could not run */
  topicsNote?: string | null;
}

// ── IngestionDropzone ─────────────────────────────────────────────────────────

// Every imported card is filed under a module, so a subject needs one first.
const NO_MODULE_MESSAGE =
  "This subject has no modules yet. Add one in Settings → Curriculum Taxonomy, then import.";

interface IngestionDropzoneProps {
  isActive?: boolean;
  onSuccess?: () => void;
}

export function IngestionDropzone({ isActive = false, onSuccess }: IngestionDropzoneProps) {
  const { subjects } = useTaxonomy();
  const [subject, setSubject] = useState("");
  const [moduleOverride, setModuleOverride] = useState("");

  useEffect(() => {
    if (subjects.length > 0 && !subject) {
      setSubject(subjects[0].id);
    }
  }, [subjects, subject]);
  const [isDraggingOver, setIsDraggingOver] = useState(false);
  const [isProcessing, setIsProcessing] = useState(false);
  const [progressMsg, setProgressMsg] = useState("");
  const [lastFile, setLastFile] = useState<string | null>(null);
  const [reports, setReports] = useState<ImportReport[]>([]);
  const [showLogs, setShowLogs] = useState(false);
  // The running batch's id: Cancel moves it on, which stops that batch
  const batchRef = useRef(0);
  const isBatchRef = useRef(false);
  const flaggedRef = useRef(0);
  // The last paper's report, for the toast that ends a one-paper import
  const lastReportRef = useRef<ImportReport | null>(null);
  const [batchPosition, setBatchPosition] = useState<{ index: number; total: number } | null>(null);
  
  const activeSubject = subjects.find(s => s.id === subject);
  const availableModules = activeSubject ? activeSubject.modules : [];

  useEffect(() => {
    if (availableModules.length > 0) {
      // Only set if current moduleOverride is not in the new available list
      if (!availableModules.find((m: any) => m.id === moduleOverride)) {
        setModuleOverride(availableModules[0].id);
      }
    } else {
      setModuleOverride("");
    }
  }, [subject, availableModules]);

  const dragCounter = useRef(0); // tracks nested enter/leave events

  useEffect(() => {
    const unlisten = listen('import-progress', (event: any) => {
      setProgressMsg(event.payload.message);
    });
    return () => { unlisten.then(f => f()); };
  }, []);

  // Structured completion report from the ingestion pipeline.
  useEffect(() => {
    const unlisten = listen('import-report', (event: any) => {
      const r = event.payload as ImportReport;
      lastReportRef.current = r;
      setReports(prev => [r, ...prev]);
      flaggedRef.current += r.quarantined.length;
      // A batch reports once, at its end; an import that read nothing fails with its own message.
      if (isBatchRef.current || r.questionsExtracted === 0) return;
      const warnings: number = r.quarantined.length;
      
      const elapsedSec = r?.totalElapsedMs 
        ? (r.totalElapsedMs / 1000).toFixed(1)
        : (((r?.timings || []).reduce((sum, t) => sum + (t?.milliseconds || 0), 0)) / 1000).toFixed(1);
      
      const timingStr = ` (took ${elapsedSec}s)`;
      
      if (warnings === 0) {
        if (r.cropRejections > 0) {
          toast.success("Import complete", {
            description: `${r.paperName}: all checks passed (${r.cropRejections} bad crops rejected).${timingStr}`,
            duration: 8000,
          });
        }
        return;
      }
      const parts: string[] = [];
      if (r.questionsExpected > 0) {
        parts.push(`${r.questionsExtracted}/${r.questionsExpected} questions extracted`);
      }
      if (warnings > 0) {
        const where = r.quarantined
          .slice(0, 3)
          .map(q => q.questionNumber ? `Q${q.questionNumber}` : q.page ? `page ${q.page}` : q.scope)
          .join(", ");
        const firstReason = r.quarantined[0]?.reason || "unknown";
        parts.push(`${warnings} item${warnings > 1 ? "s" : ""} flagged for review (${where}). Reason: ${firstReason}`);
      }
      toast.warning("Import finished with review items", {
        description: `${r.paperName}: ${parts.join(" · ")}. Flagged cards are preserved in repository for review.${timingStr}`,
        duration: 15000,
      });
    });
    return () => { unlisten.then(f => f()); };
  }, []);

  // ── Core processing logic ──────────────────────────────────────────────────

  /**
   * Import the chosen files one after another, all under the subject and
   * module on screen (the backend runs one extraction at a time). One file
   * reports as it always has; a batch reports once, at its end, and each
   * paper's own report goes to Import Logs.
   */
  async function processFiles(paths: string[]) {
    // Imports run entirely on this machine: no key, model or provider.
    const { accepted, refused } = importablePaths(paths);
    if (refused.length > 0) {
      toast.error(refused.length === 1 ? "File not imported" : `${refused.length} files not imported`, {
        description: `Only PDF, PNG, JPG and TXT files can be imported: ${refused.map(paperNameOf).join(", ")}`,
        duration: 8000,
      });
    }
    if (accepted.length === 0) return;
    if (moduleOverride.trim() === "") {
      toast.error("Ingestion failed", { description: NO_MODULE_MESSAGE, duration: 8000 });
      return;
    }

    // A cancel retires this batch: it stops here even if another starts before its import unwinds
    const batch = ++batchRef.current;
    const isBatch = accepted.length > 1;
    isBatchRef.current = isBatch;
    flaggedRef.current = 0;
    const results: PaperResult[] = [];
    setIsProcessing(true);

    for (const [i, filePath] of accepted.entries()) {
      if (batchRef.current !== batch) break;
      const paperName = paperNameOf(filePath);
      setLastFile(filePath);
      setBatchPosition(isBatch ? { index: i + 1, total: accepted.length } : null);
      setProgressMsg("");
      try {
        const questions = await invoke<any[]>("import_paper", {
          filePath,
          subject,
          moduleOverride: moduleOverride.trim(),
          paperName,
        });
        if (batchRef.current !== batch) break;
        results.push({ path: filePath, ok: true, questions: questions.length });
        if (!isBatch) {
          const count = questions.length;
          const report = lastReportRef.current;
          const topicsLine = report && report.paperName === paperName ? importTopicsLine(report) : null;
          toast.success(
            count === 1 ? "1 question extracted!" : `${count} questions extracted!`,
            { description: topicsLine ? `Paper: ${paperName}. ${topicsLine}` : `Paper: ${paperName}`, duration: topicsLine ? 9000 : 6000 }
          );
        }
      } catch (err) {
        if (batchRef.current !== batch) break;
        const errMsg = err instanceof Error ? err.message : String(err);
        results.push({ path: filePath, ok: false, error: errMsg });
        if (!isBatch) toast.error("Ingestion failed", { description: errMsg, duration: 8000 });
      }
    }

    // Cancelled: the Cancel button has already reset the screen (and, for one file, said so)
    const cancelled = batchRef.current !== batch;
    if (isBatch && results.length > 0) {
      const summary = batchSummary(results, cancelled, flaggedRef.current);
      (summary.failed ? toast.warning : toast.success)(summary.title, { description: summary.description, duration: 15000 });
    } else if (isBatch && cancelled) {
      toast.info("Import Cancelled", { description: `Stopped processing ${paperNameOf(accepted[0])}`, duration: 3500 });
    }
    if (results.some((r) => r.ok) && onSuccess) onSuccess();
    if (!cancelled) {
      isBatchRef.current = false;
      setLastFile(null);
      setBatchPosition(null);
      setProgressMsg("");
      setIsProcessing(false);
    }
  }

  // ── Native Tauri Drag-and-Drop ─────────────────────────────────────────────

  const processFilesRef = useRef(processFiles);
  useEffect(() => {
    processFilesRef.current = processFiles;
  }, [processFiles]);

  const isProcessingRef = useRef(isProcessing);
  useEffect(() => {
    isProcessingRef.current = isProcessing;
  }, [isProcessing]);

  const isActiveRef = useRef(isActive);
  useEffect(() => {
    isActiveRef.current = isActive;
  }, [isActive]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;

    import("@tauri-apps/api/webview").then(({ getCurrentWebview }) => {
      getCurrentWebview().onDragDropEvent((event) => {
        if (!isActiveRef.current) return;
        const payload = event.payload;
        if (payload.type === 'enter') {
          // Do nothing on global enter to prevent highlighting when dragging outside the zone
        } else if (payload.type === 'leave') {
          setIsDraggingOver(false);
          dragCounter.current = 0;
        } else if (payload.type === 'drop') {
          setIsDraggingOver(false);
          dragCounter.current = 0;
          const paths = payload.paths;
          if (paths && paths.length > 0 && !isProcessingRef.current) {
            // Check if dropped within the dropzone element bounding rect
            const dropzone = document.getElementById('ingestion-dropzone');
            if (dropzone && payload.position) {
              const rect = dropzone.getBoundingClientRect();
              const { x: rawX, y: rawY } = payload.position;
              const dpr = window.devicePixelRatio || 1;
              const logicalX = rawX / dpr;
              const logicalY = rawY / dpr;
              
              const isWithinRect = (px: number, py: number) => 
                px >= rect.left - 20 && px <= rect.right + 20 && py >= rect.top - 20 && py <= rect.bottom + 20;

              if (isWithinRect(rawX, rawY) || isWithinRect(logicalX, logicalY)) {
                processFilesRef.current(paths);
              }
            } else {
              // Fallback if position check fails
              processFilesRef.current(paths);
            }
          }
        }
      }).then(fn => {
        // Unmounted before the listener was registered: drop it now, or a remount adds a second one
        if (disposed) fn();
        else unlisten = fn;
      }).catch(console.error);
    }).catch(console.error);

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  // ── Native file picker ─────────────────────────────────────────────────────

  async function handleBrowse() {
    if (isProcessing) return;
    const selected = await open({
      multiple: true,
      filters: [
        { name: "Documents & Images", extensions: ["pdf", "txt", "png", "jpg", "jpeg"] },
      ],
    });
    if (selected && selected.length > 0) {
      await processFiles(Array.isArray(selected) ? selected : [selected]);
    }
  }

  // ── Drag-and-drop handlers ─────────────────────────────────────────────────

  const handleDragEnter = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    dragCounter.current += 1;
    if (dragCounter.current === 1) setIsDraggingOver(true);
  }, []);

  const handleDragLeave = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    dragCounter.current -= 1;
    if (dragCounter.current === 0) setIsDraggingOver(false);
  }, []);

  const handleDragOver = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    e.dataTransfer.dropEffect = "copy";
  }, []);

  const handleDrop = useCallback(
    (e: React.DragEvent) => {
      e.preventDefault();
      e.stopPropagation();
      dragCounter.current = 0;
      setIsDraggingOver(false);
      // The Tauri native 'tauri://drop' event will handle the actual file processing with absolute paths.
    },
    []
  );

  // ── Render ─────────────────────────────────────────────────────────────────

  return (
    <section
      className="flex flex-1 flex-col items-center justify-start sm:justify-center h-full min-h-0 px-4 sm:px-8 py-6 sm:py-12 bg-background overflow-y-auto"
      aria-label="PDF Ingestion"
    >
      {/* Page heading */}
      <div className="mb-8 text-center space-y-1 select-none">
        <h1 className="text-2xl font-bold tracking-tight text-foreground">
          Import Document
        </h1>
        <p className="text-sm text-muted-foreground max-w-md">
          Drop one paper or several below (PDF, image or plain text) and MergeMark
          imports each into your repository, under the subject and module you choose.
        </p>
      </div>

      {/* ── Controls (Subject & Module) ── */}
      <div className="flex flex-col items-center gap-4 mb-6 w-full max-w-md">
        <div className="flex flex-col gap-3 w-full">
          <div className="flex flex-wrap sm:flex-nowrap items-center gap-2 sm:gap-3">
            <label htmlFor="subject-select" className="text-sm font-medium text-foreground min-w-[100px]">
              Paper Subject:
            </label>
            <select
              id="subject-select"
              value={subject}
              onChange={(e) => setSubject(e.target.value)}
              disabled={isProcessing}
              className="h-9 w-full sm:w-[300px] rounded-md border border-input bg-background px-3 py-1 text-sm shadow-sm transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50"
            >
              {subjects.map((s) => (
                <option key={s.id} value={s.id}>{s.name}</option>
              ))}
            </select>
          </div>

          {availableModules.length === 0 && (
            <p className="text-sm text-muted-foreground italic">
              {NO_MODULE_MESSAGE}
            </p>
          )}

          {availableModules.length > 0 && (
            <div className="flex flex-wrap sm:flex-nowrap items-center gap-2 sm:gap-3">
              <label htmlFor="module-override" className="text-sm font-medium text-foreground min-w-[100px]">
                Paper Module:
              </label>
              <select
                id="module-override"
                value={moduleOverride}
                onChange={(e) => setModuleOverride(e.target.value)}
                disabled={isProcessing}
                className="h-9 w-full sm:w-[300px] rounded-md border border-input bg-background px-3 py-1 text-sm shadow-sm transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50"
              >
                {availableModules.map((m: any) => (
                  <option key={m.id} value={m.id}>{m.name}</option>
                ))}
              </select>
            </div>
          )}
        </div>

        <p className="text-xs text-muted-foreground max-w-md text-center">
          MergeMark imports question papers. Mark schemes are not imported: to keep a
          question's answer, open its card and type it in.
        </p>
      </div>

      {/* ── Dropzone card ── */}
      <div
        id="ingestion-dropzone"
        role="button"
        tabIndex={isProcessing ? -1 : 0}
        onClick={handleBrowse}
        onDragEnter={handleDragEnter}
        onDragLeave={handleDragLeave}
        onDragOver={handleDragOver}
        onDrop={handleDrop}
        aria-disabled={isProcessing}
        aria-label="Drag and drop papers here, or click to browse"
        className={cn(
          // Layout
          "relative flex flex-col items-center justify-center gap-5",
          "w-full max-w-xl h-72 rounded-2xl",
          // Border — dashed, animated colour shift on hover / drag
          "border-2 border-dashed transition-all duration-300 ease-out",
          // Base state
          "border-border/60 bg-muted/20",
          // Hover (when not processing)
          !isProcessing && "hover:border-primary/60 hover:bg-primary/5 hover:shadow-lg hover:shadow-primary/10 cursor-pointer",
          // Active drag-over state
          isDraggingOver && "border-primary bg-primary/10 shadow-xl shadow-primary/20 scale-[1.015]",
          // Processing state
          isProcessing && "cursor-not-allowed opacity-70",
          // Focus ring for keyboard users
          "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
        )}
      >
        {/* Subtle radial glow behind icon */}
        <div
          className={cn(
            "absolute inset-0 rounded-2xl transition-opacity duration-300",
            "bg-[radial-gradient(ellipse_at_center,hsl(var(--primary)/0.06)_0%,transparent_70%)]",
            isDraggingOver ? "opacity-100" : "opacity-0"
          )}
          aria-hidden
        />

        {/* Icon */}
        <div
          className={cn(
            "relative flex items-center justify-center rounded-full p-5",
            "border border-border/60 bg-muted/40 transition-all duration-300",
            isDraggingOver && "border-primary/50 bg-primary/10 shadow-md shadow-primary/20"
          )}
        >
          {isProcessing ? (
            <Loader2 className="size-10 text-primary animate-spin" />
          ) : (
            <UploadCloud
              className={cn(
                "size-10 transition-colors duration-300",
                isDraggingOver ? "text-primary" : "text-muted-foreground"
              )}
            />
          )}
        </div>

        {/* Label text */}
        <div className="relative text-center space-y-1 px-4">
          {isProcessing ? (
            <>
              <p className="text-base font-semibold text-foreground">
                Processing…
              </p>
              <p className="text-xs text-primary truncate max-w-xs pb-1 font-medium">
                {progressMsg}
              </p>
              <p className="text-xs text-muted-foreground truncate max-w-xs pb-2">
                {batchPosition && `File ${batchPosition.index} of ${batchPosition.total}: `}
                {lastFile ? paperNameOf(lastFile) : ""}
              </p>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  batchRef.current += 1;
                  const wasBatch = isBatchRef.current;
                  isBatchRef.current = false;
                  setIsProcessing(false);
                  setProgressMsg("");
                  setLastFile(null);
                  setBatchPosition(null);
                  // A batch says what it finished when its import unwinds
                  if (!wasBatch) {
                    toast.info("Import Cancelled", {
                      description: `Stopped processing ${lastFile ? paperNameOf(lastFile) : "import"}`,
                      duration: 3500,
                    });
                  }
                  invoke("cancel_import").catch(console.error);
                }}
                className="pointer-events-auto px-4 py-1.5 text-xs font-semibold text-destructive-foreground bg-destructive hover:bg-destructive/90 rounded-md transition-all shadow-sm active:scale-95"
              >
                Cancel Import
              </button>
            </>
          ) : (
            <>
              <p className="text-base font-semibold text-foreground">
                {isDraggingOver
                  ? "Release to import"
                  : "Drag & Drop Past Papers here"}
              </p>
              <p className="text-xs text-muted-foreground">
                or{" "}
                <span className="text-primary font-medium underline underline-offset-2">
                  click to browse
                </span>{" "}
                · PDF, Image, or TXT accepted
              </p>
            </>
          )}
        </div>

        {/* Animated border pulse when dragging */}
        {isDraggingOver && (
          <span
            className="absolute inset-0 rounded-2xl border-2 border-primary animate-ping opacity-20 pointer-events-none"
            aria-hidden
          />
        )}
      </div>

      {/* Accepted formats hint */}
      <div className="mt-6 flex items-center gap-2 text-xs text-muted-foreground select-none">
        <FileText className="size-3.5 opacity-60" aria-hidden />
        <span>Accepted: .pdf, .png, .jpg, .txt (up to 100 pages per file)</span>
      </div>

      {/* ── Import Logs Modal ── */}
      {reports.length > 0 && (
        <div className="mt-8 select-none">
          <Button variant="outline" onClick={() => setShowLogs(true)} className="gap-2">
            <FileText className="size-4" />
            View Import Logs ({reports.length})
          </Button>

          <Dialog open={showLogs} onOpenChange={setShowLogs}>
            <DialogContent className="max-w-2xl max-h-[85vh] flex flex-col p-6">
              <DialogHeader>
                <DialogTitle>Import Logs</DialogTitle>
              </DialogHeader>
              <div className="flex-1 overflow-y-auto space-y-4 pr-2 py-2">
                {reports.map((r, i) => {
                  const hasWarnings = r.quarantined.length > 0 || r.marksChecksumOk === false;
                  return (
                    <div key={i} className="border border-border/50 rounded-lg p-4 bg-muted/20">
                      <div className="flex items-center gap-2 mb-2">
                        {hasWarnings ? (
                          <AlertTriangle className="size-5 text-yellow-500" />
                        ) : (
                          <CheckCircle2 className="size-5 text-green-500" />
                        )}
                        <h3 className="font-semibold text-foreground text-lg">{r.paperName}</h3>
                      </div>
                      
                      <p className="text-sm text-muted-foreground mb-4">
                        {r.questionsExtracted}/{r.questionsExpected} questions extracted.
                        {r.questionsSkipped > 0 && ` (${r.questionsSkipped} skipped because they were already extracted).`}
                        {r.marksChecksumOk === false && " Marks don't match the printed paper total."}
                      </p>
                      {importTopicsLine(r) && <p className="text-sm text-muted-foreground -mt-2 mb-4">{importTopicsLine(r)}</p>}

                      {r.quarantined.length > 0 && (
                        <div className="mb-4">
                          <span className="text-xs font-semibold text-destructive uppercase tracking-wider">Quarantined ({r.quarantined.length})</span>
                          <ul className="mt-2 space-y-2">
                            {r.quarantined.map((q, idx) => (
                              <li key={idx} className="text-sm text-foreground bg-destructive/10 px-3 py-2 rounded-md border border-destructive/20">
                                <span className="font-medium mr-2">{q.questionNumber ? `Q${q.questionNumber}` : q.page ? `Page ${q.page}` : q.scope}:</span>
                                {q.reason}
                              </li>
                            ))}
                          </ul>
                        </div>
                      )}

                      {r.anomalies && r.anomalies.length > 0 && (
                        <div className="mb-4">
                          <span className="text-xs font-semibold text-yellow-500 uppercase tracking-wider">Anomalies ({r.anomalies.length})</span>
                          <ul className="mt-2 space-y-2">
                            {r.anomalies.map((a, idx) => (
                              <li key={idx} className="text-sm text-foreground bg-yellow-500/10 px-3 py-2 rounded-md border border-yellow-500/20">
                                {a}
                              </li>
                            ))}
                          </ul>
                        </div>
                      )}

                      <div className="text-xs font-medium text-muted-foreground/70 pt-2 border-t border-border/50 flex flex-wrap gap-x-4 gap-y-1">
                        {r.deterministic !== undefined && <span>Clean: {r.deterministic}</span>}
                        {r.recovered !== undefined && r.recovered > 0 && <span>Kept for review: {r.recovered}</span>}
                        <span>Crops Rejected: {r.cropRejections}</span>
                        {r.figuresDetected !== undefined && r.figuresDetected > 0 && (
                          <span className="text-emerald-500 font-semibold">Figures detected: {r.figuresDetected}</span>
                        )}
                        {r.pagesNotTranscribed && r.pagesNotTranscribed.length > 0 && (
                          <span className="text-yellow-500 font-semibold">Pages not transcribed: {r.pagesNotTranscribed.join(", ")}</span>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </DialogContent>
          </Dialog>
        </div>
      )}
    </section>
  );
}
