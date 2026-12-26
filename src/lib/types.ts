export type StackStatus = 'starting' | 'ok' | 'backend_down';
export type StartupPhase = 'spawning_backend' | 'ready';
export type NetworkTier = 'local' | 'personal' | 'remote';

export interface FilingConfig {
  auto_sort?: boolean;
  confidence_threshold: number;
  max_new_tags: number;
}

export interface Config {
  schema: number;
  providers: ProviderProfile[];
  /** The engine's app default: the provider of the Ask model. */
  active_provider_id: string | null;
  needs_default_provider: boolean;
  /** Seconds a model may stay silent before its use's fallback is tried. */
  provider_timeout_secs: number;
  /** Minutes of vault inactivity before it locks itself (0 = only when asked). */
  vault_autolock_minutes: number;
  theme: string;
  /** The palette and page face: `classic` | `modern` | `cli`. */
  theme_style: string;
  /** Whole-page zoom, 0.5–2.0 (Appearance, Ctrl+= / Ctrl+- / Ctrl+0). */
  zoom: number;
  /** Bacon's own spellchecker (desktop; Android keeps the keyboard's). */
  spellcheck_enabled: boolean;
  /** The spelling dictionary: `en-US` | `en-GB`. */
  spellcheck_locale: string;
  ask_shortcut: string;
  hotkeys: Record<string, string>;
  ribbon_position: string;
  decision_model: DecisionModelSettings;
  citation_style: string;
  /** The model, effort and optional fallback of each AI use. */
  ai_defaults: AiDefaults;
  /** Summarizes the older part of a long chat; null = the engine's own order. */
  summary_model: ModelRef | null;
  bigtiny_command: string | null;
  bigtiny_args: string[] | null;
  setup_completed: boolean;
  kitty_tools_enabled: boolean;
  web_tools_enabled: boolean;
  /** Ask everything, comments and the partner may search the library themselves. */
  library_tools_enabled: boolean;
  partner_mcp_servers: string[];
  /** A file or folder path the user names in a chat turn becomes readable
      (read-only) for that conversation (Advanced settings toggle). */
  grant_mentioned_paths: boolean;
  /** Tag marking notes to include as author context in Partner, Critique, and Comments. */
  author_context_tag: string;
  /** The note holding the user's style sheet (Style Calibration); null = none. */
  style_sheet_note_id: string | null;
  /** When the style sheet was last built (RFC 3339). */
  style_sheet_built_at: string | null;
  /** While-you-type typography (Appearance), each on by default. The dash
      toggle governs only the conversions, not the markdown-correctness escapes. */
  smart_quotes: boolean;
  smart_ellipses: boolean;
  smart_dashes: boolean;
  filing: FilingConfig;
}

/** One model at one provider. */
export interface ModelRef {
  provider_id: string;
  model: string;
}

export interface FallbackChoice {
  model: ModelRef;
  /** null = the model's default level. */
  effort: string | null;
}

/** One AI use's model, effort and fallback. `model: null` = not chosen
    (the use refuses to run); `effort: null` = that model's default level. */
export interface UseDefault {
  model: ModelRef | null;
  effort: string | null;
  fallback: FallbackChoice | null;
}

export type ModelUse = 'comments' | 'partner' | 'ask' | 'organize';

export interface AiDefaults {
  comments: UseDefault;
  partner: UseDefault;
  /** Ask everything and folder chat. */
  ask: UseDefault;
  /** Tagging, filing, titles and reading images: image-reading models only. */
  organize: UseDefault;
}

/** A provider's model, described from OpenRouter's catalog
    (`ai_models/mod.rs`). Lists arrive already ranked. */
export interface ModelInfo {
  provider_id: string;
  provider_name: string;
  provider_type: string;
  model: string;
  name: string;
  enabled: boolean;
  vision: boolean;
  in_catalog: boolean;
  created: number | null;
  price_out_per_m: number | null;
  /** '$' ≤ $3, '$$' ≤ $8, '$$$' above (per million output tokens). */
  price_tier: '$' | '$$' | '$$$' | 'free' | null;
  intelligence: number | null;
}

/** A model's detected reasoning levels (`effort/mod.rs`, after Kitty). */
export interface CardEffort {
  /** Lowest first, Off (0 stars) first when offered; empty = no control. */
  options: { value: string; name: string; stars: number }[];
  default_value: string | null;
  source_label: string | null;
  detected: boolean;
}

export interface ProviderProfile {
  id: string;
  name: string;
  provider_type: string;
  base_url: string;
  /** Every model the provider listed. */
  models: string[];
  /** Switched off: shown nowhere else in Bacon. */
  disabled_models: string[];
  /** Marked as reading images (for models the catalog does not know). */
  vision_models: string[];
  is_trusted: boolean;
  temperature: number | null;
  top_p: number | null;
  top_k: number | null;
  min_p: number | null;
  presence_penalty: number | null;
  frequency_penalty: number | null;
  max_tokens: number | null;
  context_length: number | null;
  parallel_slots: number | null;
  supports_tools: boolean | null;
  created_at: string;
}

export interface ProviderView extends ProviderProfile {
  network_tier: NetworkTier;
  requires_key: boolean;
  has_secret: boolean;
}

export interface McpServer {
  id: string;
  name: string;
  transport: string;
  command: string | null;
  args: string[];
  url: string | null;
  env: Record<string, string>;
  headers: Record<string, string>;
  timeout_s: number | null;
  enabled: boolean;
  status: string;
  error_message: string | null;
}

export interface EngineInfo {
  status: StackStatus;
  port: number | null;
  instance_id: string | null;
  daemon_version: string | null;
  spawned_by_us: boolean;
  restart_needed: boolean;
  startup_error: string | null;
}

export interface Folder {
  id: string;
  parent_id: string | null;
  name: string;
  is_system: boolean;
}

export interface Note {
  id: string;
  folder_id: string;
  title: string;
  body_md: string;
  created_at: string;
  updated_at: string;
  placed_by: 'default' | 'user' | 'model';
  created_by: 'user' | 'tool';
  /** Stored sealed (a note in an encrypted vault); the text here is opened. */
  encrypted: boolean;
  /** Marked by the user as a writing sample for Style Calibration. */
  is_style_sample: boolean;
}

export interface NoteSummary {
  id: string;
  folder_id: string;
  title: string;
  updated_at: string;
  placed_by: 'default' | 'user' | 'model';
  created_by: 'user' | 'tool';
  /** Encrypted and the vault is locked: the title is a placeholder. */
  locked: boolean;
}

export interface VaultStatus {
  encrypted: boolean;
  /** Readable now: not encrypted, or encrypted and unlocked. */
  unlocked: boolean;
  note_count: number;
}

export interface Tag {
  id: string;
  name: string;
}

/** A note or a source, as the notes list tags it. */
export interface TagTarget {
  kind: 'note' | 'source';
  id: string;
}

export interface VersionMeta {
  id: string;
  title: string;
  created_at: string;
  cause: 'edit' | 'suggestion' | 'tool' | 'restore' | 'milestone';
  /** A milestone's name; null for an ordinary version. */
  label: string | null;
  /** Pinned versions are never thinned. */
  pinned: boolean;
}

export interface Version extends VersionMeta {
  note_id: string;
  body_md: string;
}

export interface FilingEntry {
  id: string;
  note_id: string;
  from_folder: string;
  to_folder: string;
  tags_added: string[];
  at: string;
  undone: boolean;
}

export interface ApprovalDecided {
  action_id: string;
  session_id: string;
  tool_name: string;
  decision: 'allow' | 'reject';
  reason: string | null;
  answered: boolean;
  auto?: boolean;
}

export interface ApprovalRuleProposal {
  root_path: string;
  label: string;
  explanation: string;
}

export interface ApprovalPrompt {
  action_id: string;
  session_id: string;
  tool_name: string;
  title: string;
  summary: string;
  detail: string;
  origin: string;
  paths: string[];
  reason: string | null;
  escalated: boolean;
  always_allow: ApprovalRuleProposal[];
  allow_label: string;
}

export interface ApprovalRule {
  id: string;
  root_path: string;
  label: string;
  created_at: string;
}

export interface ApprovalResolved {
  action_id: string;
  session_id: string | null;
  timed_out: boolean;
}

export interface SearchHit {
  chunk_id: string;
  note_id: string | null;
  source_id: string | null;
  title: string;
  folder_id: string;
  text: string;
  page: number | null;
  read_by: 'text' | 'vision';
  score: number;
  genre_id?: string;
  genre_name?: string;
  subjects?: string[];
}

export interface SearchFilters {
  genre_id?: string | null;
  schema_type?: string | null;
  subject_ids?: string[];
}

export interface SearchResponse {
  hits: SearchHit[];
  embedding_available: boolean;
  embedding_model: string | null;
}

export interface IndexStatus {
  indexing: boolean;
  model: string | null;
}

export interface EmbeddingStatus {
  model_on_disk: boolean;
  path: string | null;
  using_kitty_copy: boolean;
  engine_has_model: boolean;
  downloading: boolean;
  download_id: string | null;
  received: number;
  total: number | null;
  partial: boolean;
  restart_needed: boolean;
}

export interface DownloadProgress {
  download_id: string;
  model: string;
  received: number;
  total: number | null;
  done: boolean;
  error: string | null;
}

export interface Source {
  id: string;
  folder_id: string;
  kind: string;
  title: string;
  origin: string;
  fingerprint: string;
  imported_at: string;
}

export interface ImportResult {
  title: string;
  status: 'imported' | 'updated' | 'already' | 'error';
  source_id: string | null;
  message: string | null;
}

export interface ExportCheck {
  kind: 'heading_skip' | 'image_alt' | 'table_header';
  line: number;
  message: string;
  image_src: string | null;
}

export interface FolderExportPreview {
  note_count: number;
  folder_count: number;
  checks: ExportCheck[];
}

export interface CommentThread {
  id: string;
  note_id: string;
  anchor_start: number;
  anchor_end: number;
  anchor_quote: string;
  session_id: string | null;
  status: 'open' | 'detached' | 'resolved';
  /** Set when a partner critique opened the thread: what it found here
      (markdown), shown as the thread's first card. */
  finding: string | null;
  /** A personal margin note saved without asking the model. */
  user_note: string | null;
  /** Set on the threads of one partner Revise (each a change to review). */
  revision_id: string | null;
}

export interface Suggestion {
  id: string;
  thread_id: string;
  range_start: number;
  range_end: number;
  replacement: string;
  status: 'pending' | 'accepted' | 'rejected';
  /** A critique sketch's label ("Structural - …"); null = a proposed edit. */
  label: string | null;
}

/** The user's note on a passage of an imported source (never sent to a model). */
export interface SourceNote {
  id: string;
  source_id: string;
  /** UTF-8 byte offsets into the source's text. */
  anchor_start: number;
  anchor_end: number;
  anchor_quote: string;
  body: string;
  created_at: string;
  updated_at: string;
}

export interface ThreadView extends CommentThread {
  suggestions: Suggestion[];
  /** Comments waiting for a model to be reachable (offline). */
  waiting: number;
}

export interface HistoryMessage {
  role: string;
  text: string;
  /** Passages an assistant message cites (resolved server-side). */
  citations: Citation[];
}

export interface Conversation {
  id: string;
  scope_folder_id: string | null;
  session_id: string | null;
  title: string;
  created_at: string;
}

export interface AskContext {
  engine_up: boolean;
  /** The Ask model and its provider, "model (provider)". */
  provider_name: string | null;
  /** The Ask model's own name. */
  model_name: string | null;
  /** The comments model's name. */
  comments_model: string | null;
  embedding_available: boolean;
  /** Questions to start with, drawn from the library. */
  starters: string[];
}

/** What the user has in front of them while asking. */
export interface AskFocus {
  note_id: string | null;
  selection: string | null;
}

/** Which chat surface a Stop is for. */
export type TurnKind = 'ask' | 'comment' | 'partner';

/** A partner Revise whose changes wait for review in the note. */
export interface PendingRevision {
  id: string;
  pending: number;
}

export interface AcceptedRevision {
  note: Note;
  applied: number;
  skipped: number;
}

/** A note or source the chat composers' `@` list offers. */
export interface MentionCandidate {
  id: string;
  title: string;
  kind: 'note' | 'source';
  /** Its folder, to tell same-titled documents apart. */
  folder: string;
}

export interface Citation {
  chunk_id: string;
  note_id: string | null;
  source_id: string | null;
  title: string;
  page: number | null;
  /** The page number printed on that page, when the import read it. */
  page_label?: string | null;
  read_by: 'text' | 'vision';
}

/** Library changes Ask everything made from one answer (`organize.rs`). */
export interface AppliedChanges {
  /** For Undo; null when nothing was changed. */
  batch_id: string | null;
  lines: { text: string; applied: boolean }[];
}

/** A chat that was sent text from a note (`commands/quoting.rs`). */
export interface QuotingChat {
  kind: 'ask' | 'folder' | 'comment' | 'partner';
  /** The conversation, the thread, or the note whose partner chat it is. */
  id: string;
  title: string;
  /** The folder, or the note, it belongs to. */
  place: string | null;
}

export interface Quoting {
  chats: QuotingChat[];
  /** Chats whose messages could not be read. */
  unchecked: number;
}

export interface AskDone {
  conversation_id: string;
  text: string;
  error: string | null;
  citations: Citation[];
  changes: AppliedChanges | null;
  /** The user pressed Stop. */
  stopped?: boolean;
}

export interface ContextUsed {
  sources: number;
  style_sheet: boolean;
  author_samples: number;
  open_comments: number;
  protected: number;
  web_enabled: boolean;
  craft_only: boolean;
  note_mode: 'full' | 'diff' | 'unchanged' | string;
}

export interface CommentDone {
  thread_id: string;
  text: string;
  error: string | null;
  suggestion_id: string | null;
  citations: Citation[];
  context_used?: ContextUsed | null;
}

export interface ProtectedSpan {
  title: string;
  quote: string;
  reason: string;
}

export interface PartnerSelection {
  start: number;
  quote: string;
}

/** A partner chat's own model and effort; null = the Writing partner
    choice in Settings → AI models. Both revert with every new chat. */
export interface PartnerSettings {
  model: ModelRef | null;
  effort: string | null;
  /** A critique brief waits for Run critique. */
  critique_brief: boolean;
  /** Passages the last critique marked under "What's strong (protect these)". */
  protected_spans: ProtectedSpan[];
  /** A Revise whose changes wait for review in the note. */
  pending_revision: PendingRevision | null;
}

/** What a critique run marked in the note. */
export interface CritiqueMarked {
  /** Findings anchored as comment threads. */
  marked: number;
  /** Titles of findings whose passage could not be found in the note. */
  missed: string[];
  /** Earlier critique threads put away (resolved) to make room. */
  retired: number;
}

/** What saving the open note came to. */
export interface SaveOutcome {
  note: Note;
  /** The note had changed since the edit began: nothing was written. */
  changed: boolean;
}

export interface PartnerDone {
  note_id: string;
  text: string;
  error: string | null;
  citations: Citation[];
  /** Set when a revision turn wrote the note: the editor adopts it. */
  note: Note | null;
  /** Set when "Save as new note" made a note from the draft. */
  new_note: Note | null;
  /** Set when a critique run marked the note. */
  critique: CritiqueMarked | null;
  /** Compact summary of what context Bacon sent on this turn. */
  context_used?: ContextUsed | null;
  /** Version snapshot right before Write/Revise modified the note. */
  version_id: string | null;
  /** True when the note already had text before this write. */
  had_prior_text: boolean;
  /** Titles of critique-protected passages altered by this Write/Revise. */
  protected_touched?: string[];
  /** The user pressed Stop. */
  stopped?: boolean;
  /** Set when a Revise marked its changes in the note for review. */
  revision?: PendingRevision | null;
}

/** A comment's live position as the editor sees it (UTF-8 byte offsets). */
export interface AnchorSync {
  id: string;
  start: number;
  end: number;
  quote: string;
}

export type FilingOutcome =
  | {
      outcome: 'filed';
      entry_id: string;
      decision_id: string;
      folder_name: string;
      tags_added: string[];
    }
  | { outcome: 'stayed'; decision_id: string }
  | { outcome: 'skipped' };

/** One automatic filing decision, as Settings shows it. */
export interface FilingDecision {
  id: string;
  note_id: string;
  note_title: string;
  /** The folder the note was filed into; null when it stayed in To Be Filed. */
  folder_id: string | null;
  folder_name: string | null;
  confidence: number;
  source: 'decision_model' | 'provider';
  alternatives: { folder_id: string; folder_name: string; score: number }[];
  /** The log entry to undo, while the move is still in effect. */
  undoable_entry_id: string | null;
  corrected_to: string | null;
  corrected_name: string | null;
  current_folder_id: string;
  current_folder_name: string;
  at: string;
}

export interface DecisionModelSettings {
  enabled: boolean;
  dialect: string;
  url: string;
  model: string | null;
}

export interface ProbeResult {
  ok: boolean;
  rtt_ms: number | null;
  error: string | null;
}

export interface FilingFiledEvent {
  note_id: string;
  entry_id: string;
  title: string;
  folder_name: string;
  tags_added: string[];
}

export interface VisionResult {
  pages_read: number;
  pages_failed: number;
  /** Pages that needed vision when the run started. */
  image_only_pages: number;
  /** Pages still waiting after it (beyond the page count, or failed). */
  remaining: number;
}

export interface AltDraft {
  alt: string;
}

export type StatusPhase = 'prep' | 'thinking' | 'tool' | 'post' | 'clear';

export interface AskStatusEvent {
  conversation_id: string;
  status: string;
  phase: StatusPhase;
}

export interface CommentStatusEvent {
  thread_id: string;
  status: string;
  phase: StatusPhase;
}

export interface PartnerStatusEvent {
  note_id: string;
  status: string;
  phase: StatusPhase;
}

/** How a note is laid out as a PDF (`export_pdf`). */
export interface PdfOptions {
  page_size: 'letter' | 'a4';
  /** The title at the top of each page and page numbers at the foot. */
  header_footer: boolean;
  title: string;
}

export type AppMcpState = 'not_installed' | 'installed' | 'outdated' | 'invalid_config';
export type ClaudeMcpState = AppMcpState;

export interface BaconMcpStatus {
  supported: boolean;
  binary_path: string | null;
  kitty_config_path: string | null;
  kitty_detected: boolean;
  kitty_state: AppMcpState;
  kitty_installed_command: string | null;
  claude_config_path: string | null;
  claude_detected: boolean;
  claude_state: AppMcpState;
  installed_command: string | null;
}

// --- Genre & Subject Taxonomy ---

export interface GenreInfo {
  id: string;
  name: string;
  family: string;
  definition: string;
  default_schema_type: string;
  allowed_schema_types: string[];
  main_entity_types: string[];
  is_local: boolean;
}

export interface Subject {
  id: string;
  name: string;
  description: string;
  status: 'provisional' | 'established';
  created_by: string;
  created_at: string;
  updated_at: string;
}

export interface SubjectSummary {
  id: string;
  name: string;
  description: string;
  status: 'provisional' | 'established';
  created_by: string;
  aliases: string[];
  item_count: number;
  updated_at: string;
}

export interface ItemClassification {
  item_kind: 'note' | 'source';
  item_id: string;
  genre_id: string;
  genre_name: string;
  schema_type: string;
  main_entity_type: string | null;
  set_by: string;
  confidence: number;
  reason: string;
  confirmed_at: string | null;
  needs_look: boolean;
  needs_look_reason: string | null;
  sorted_word_count: number;
  sorted_fingerprint: string;
  updated_at: string;
}

export interface ItemSubjectView {
  subject_id: string;
  name: string;
  description: string;
  status: 'provisional' | 'established';
  is_primary: boolean;
  set_by: string;
  confidence: number;
  reason: string;
  confirmed_at: string | null;
  assigned_at: string;
}

export interface ItemTaxonomy {
  classification: ItemClassification | null;
  subjects: ItemSubjectView[];
}

export interface SidebarChildCount {
  id: string;
  name: string;
  count: number;
}

export interface SidebarGenre {
  id: string;
  name: string;
  family: string;
  count: number;
  latest_at: string;
  subjects: SidebarChildCount[];
}

export interface SidebarSubject {
  id: string;
  name: string;
  description: string;
  status: 'provisional' | 'established';
  count: number;
  latest_at: string;
  genres: SidebarChildCount[];
}

export interface SidebarTaxonomy {
  needs_look_count: number;
  genres: SidebarGenre[];
  subjects: SidebarSubject[];
}

export interface ItemFilter {
  genre_id: string | null;
  schema_type: string | null;
  subject_ids: string[];
  folder_id: string | null;
  needs_look: boolean;
}

export interface FilteredNote extends NoteSummary {
  genre_id: string | null;
  genre_name: string | null;
  primary_subject: string | null;
  needs_look: boolean;
}

export interface FilteredSource extends Source {
  genre_id: string | null;
  genre_name: string | null;
  primary_subject: string | null;
  needs_look: boolean;
}

export interface FilteredItems {
  notes: FilteredNote[];
  sources: FilteredSource[];
}

export interface SmartView {
  id: string;
  name: string;
  filter: ItemFilter;
  created_at: string;
}

export interface SortingLogEntry {
  id: string;
  batch_id: string | null;
  kind: string;
  item_kind: string | null;
  item_id: string | null;
  summary: string;
  created_at: string;
  undone_at: string | null;
  is_undoable: boolean;
}

export interface SortingMetricsSummary {
  total_sorted: number;
  needs_look_count: number;
  total_subjects: number;
  provisional_subjects: number;
  corrections_30d: number;
  sorts_30d: number;
  merges_applied: number;
  merges_undone: number;
  splits_applied: number;
  splits_undone: number;
}

export interface ReviewBatchItem {
  item_kind: 'note' | 'source';
  item_id: string;
  title: string;
  snippet: string;
  folder_id: string;
  folder_name: string;
  classification: ItemClassification;
  subjects: ItemSubjectView[];
}

export interface LegacyTagSummary {
  id: string;
  name: string;
  item_count: number;
}

export interface TagMergeSuggestion {
  from_tag_id: string;
  from_name: string;
  into_tag_id: string;
  into_name: string;
}

export interface FolderHintPreview {
  folder_id: string;
  folder_name: string;
  genre_id: string;
  genre_name: string;
  unclassified_count: number;
}

export interface MigrationPreview {
  unclassified_notes: number;
  unclassified_sources: number;
  total_unclassified_eligible: number;
  legacy_tags: LegacyTagSummary[];
  duplicate_tag_merges: TagMergeSuggestion[];
  folder_hints: FolderHintPreview[];
  author_context_tag: string | null;
}

export interface MigrationOptions {
  convert_tags: boolean;
  approved_tag_merges: [string, string][];
  use_folder_hints: boolean;
  run_ai_sort: boolean;
}

export interface MigrationSummary {
  batch_id: string;
  tags_converted: number;
  folder_hints_applied: number;
  items_sorted: number;
  needs_look: number;
  cancelled: boolean;
}

export interface MigrationProgressEvent {
  phase: string;
  done: number;
  total: number;
  message: string;
}

export interface UpkeepSummary {
  batch_id: string;
  merges_applied: number;
  splits_applied: number;
}

export interface FolderRule {
  id: string;
  name: string;
  folder_id: string;
  folder_name: string;
  filter: ItemFilter;
  enabled: boolean;
  created_at: string;
}

export interface FolderGatherItem {
  item_kind: 'note' | 'source';
  item_id: string;
  title: string;
  current_folder_id: string;
  current_folder_name: string;
  reason: string;
}

export interface FolderGatherPreview {
  target_folder_name: string;
  target_folder_id: string | null;
  items: FolderGatherItem[];
  filter: ItemFilter;
}

export interface GatherTargetItem {
  item_kind: 'note' | 'source';
  item_id: string;
}

export interface FolderGatherApplied {
  log_entry_id: string;
  folder_id: string;
  folder_name: string;
  moved_count: number;
  rule_id: string | null;
}
