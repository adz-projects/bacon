import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import type { MenuRequest } from '@/lib/contextMenu';
import type { Reference } from '@/lib/citation';
import { DeltaChannel } from '@/lib/deltas';
import type {
  ApprovalDecided,
  ApprovalPrompt,
  ApprovalResolved,
  ApprovalRule,
  AltDraft,
  AskContext,
  AskDone,
  AskStatusEvent,
  BaconMcpStatus,
  CardEffort,
  Citation,
  CommentDone,
  CommentStatusEvent,
  Config,
  Conversation,
  AcceptedRevision,
  AskFocus,
  TurnKind,
  DownloadProgress,
  EmbeddingStatus,
  EngineInfo,
  ExportCheck,
  FolderExportPreview,
  FilingEntry,
  FilingFiledEvent,
  FilingOutcome,
  FilingDecision,
  ProbeResult,
  Folder,
  AnchorSync,
  HistoryMessage,
  ImportResult,
  PdfOptions,
  IndexStatus,
  McpServer,
  ModelInfo,
  ModelRef,
  Note,
  SaveOutcome,
  NoteSummary,
  MentionCandidate,
  PartnerDone,
  PartnerSelection,
  PartnerSettings,
  PartnerStatusEvent,
  ProviderProfile,
  ProviderView,
  Quoting,
  SearchFilters,
  SearchResponse,
  Source,
  StackStatus,
  StartupPhase,
  Tag,
  TagTarget,
  ThreadView,
  Version,
  VersionMeta,
  VaultStatus,
  VisionResult,
  SourceNote,
  GenreInfo,
  Subject,
  SubjectSummary,
  ItemClassification,
  ItemTaxonomy,
  SidebarTaxonomy,
  ItemFilter,
  FilteredItems,
  SmartView,
  SortingLogEntry,
  SortingMetricsSummary,
  ReviewBatchItem,
  MigrationPreview,
  MigrationOptions,
  MigrationSummary,
  MigrationProgressEvent,
  UpkeepSummary,
  FolderRule,
  FolderGatherPreview,
  GatherTargetItem,
  FolderGatherApplied,
} from './types';

export const ipc = {
  /** A line in bacon.log saying what the page is about to do natively. Names and counts only: never note text or paths. */
  logBreadcrumb: (event: string) => invoke<void>('breadcrumb', { event }),
  listPendingApprovals: () => invoke<ApprovalPrompt[]>('list_pending_approvals'),
  answerApproval: (
    actionId: string,
    decision: 'allow' | 'always_allow' | 'reject',
    message?: string | null
  ) => invoke<void>('answer_approval', { actionId, decision, message: message ?? null }),
  listApprovalRules: () => invoke<ApprovalRule[]>('list_approval_rules'),
  deleteApprovalRule: (id: string) => invoke<void>('delete_approval_rule', { id }),
  getConfig: () => invoke<Config>('get_config'),
  patchConfig: (patch: Record<string, unknown>) => invoke<Config>('patch_config', { patch }),
  getConfigRecovered: () => invoke<boolean>('get_config_recovered'),

  listProviders: () => invoke<ProviderView[]>('list_providers'),
  upsertProvider: (profile: ProviderProfile, secret: string | null) =>
    invoke<ProviderView>('upsert_provider', { profile, secret }),
  deleteProvider: (id: string) => invoke<void>('delete_provider', { id }),
  testProviderConnection: (id: string) => invoke<string>('test_provider_connection', { id }),
  testProviderDraft: (profile: ProviderProfile, secret: string | null) =>
    invoke<string>('test_provider_draft', { profile, secret }),
  /** The models a provider lists; a key typed into the form wins. */
  discoverProviderModels: (
    providerType: string,
    baseUrl: string,
    providerId: string | null,
    secret: string | null
  ) => invoke<string[]>('discover_provider_models', { providerType, baseUrl, providerId, secret }),
  /** A provider's models (switched off ones too), described and ranked. */
  describeProviderModels: (profile: ProviderProfile) =>
    invoke<ModelInfo[]>('describe_provider_models', { profile }),
  /** Every switched-on model of every provider, ranked. */
  listModels: () => invoke<ModelInfo[]>('list_models'),

  listMcpServers: () => invoke<McpServer[]>('list_mcp_servers'),
  addMcpServer: (spec: Record<string, unknown>) => invoke<string>('add_mcp_server', { spec }),
  updateMcpServer: (id: string, patch: Record<string, unknown>) =>
    invoke<void>('update_mcp_server', { id, patch }),
  deleteMcpServer: (id: string) => invoke<void>('delete_mcp_server', { id }),
  setMcpServerEnabled: (id: string, enabled: boolean) =>
    invoke<void>('set_mcp_server_enabled', { id, enabled }),
  connectMcpServer: (id: string) => invoke<void>('connect_mcp_server', { id }),
  getKittyToolsEnabled: () => invoke<boolean>('get_kitty_tools_enabled'),
  setKittyToolsEnabled: (enabled: boolean) => invoke<void>('set_kitty_tools_enabled', { enabled }),
  getWebToolsEnabled: () => invoke<boolean>('get_web_tools_enabled'),
  setWebToolsEnabled: (enabled: boolean) => invoke<void>('set_web_tools_enabled', { enabled }),
  getLibraryToolsEnabled: () => invoke<boolean>('get_library_tools_enabled'),
  setLibraryToolsEnabled: (enabled: boolean) =>
    invoke<void>('set_library_tools_enabled', { enabled }),
  getPartnerMcpServers: () => invoke<string[]>('get_partner_mcp_servers'),
  setMcpServerPartner: (id: string, on: boolean) =>
    invoke<void>('set_mcp_server_partner', { id, on }),
  getBraveKeySet: () => invoke<boolean>('get_brave_key_set'),
  /** A key stores it; '' clears it. The key is never read back. */
  setBraveKey: (apiKey: string) => invoke<void>('set_brave_key', { apiKey }),
  baconMcpStatus: () => invoke<BaconMcpStatus>('bacon_mcp_status'),
  installBaconMcpKitty: () => invoke<BaconMcpStatus>('install_bacon_mcp_kitty'),
  uninstallBaconMcpKitty: () => invoke<BaconMcpStatus>('uninstall_bacon_mcp_kitty'),
  installBaconMcpClaude: () => invoke<BaconMcpStatus>('install_bacon_mcp_claude'),
  uninstallBaconMcpClaude: () => invoke<BaconMcpStatus>('uninstall_bacon_mcp_claude'),

  getStackStatus: () => invoke<StackStatus>('get_stack_status'),
  getStartupPhase: () => invoke<StartupPhase>('get_startup_phase'),
  getEngineInfo: () => invoke<EngineInfo>('get_engine_info'),
  restartBackend: (force: boolean) => invoke<unknown>('restart_backend', { force }),

  listFolders: () => invoke<Folder[]>('list_folders'),
  createFolder: (name: string, parentId: string | null) =>
    invoke<Folder>('create_folder', { name, parentId }),
  renameFolder: (id: string, name: string) => invoke<void>('rename_folder', { id, name }),
  moveFolder: (id: string, parentId: string | null) =>
    invoke<void>('move_folder', { id, parentId }),
  deleteFolder: (id: string) => invoke<void>('delete_folder', { id }),

  listNotes: (folderId: string | null, tagId: string | null) =>
    invoke<NoteSummary[]>('list_notes', { folderId, tagId }),
  createNote: (folderId: string | null, title: string | null) =>
    invoke<Note>('create_note', { folderId, title }),
  getNote: (id: string) => invoke<Note>('get_note', { id }),
  updateNote: (id: string, title: string | null, bodyMd: string | null) =>
    invoke<Note>('update_note', { id, title, bodyMd }),
  /** Save the open note. `base` is the stored text the edit grew from: when the
      note has changed since (another window, bacon-mcp), nothing is written and
      `changed` comes back true with the note as it now is. */
  saveNote: (id: string, title: string, bodyMd: string, base: { title: string; body_md: string }) =>
    invoke<SaveOutcome>('save_note', {
      id,
      title,
      bodyMd,
      baseTitle: base.title,
      baseBody: base.body_md,
    }),
  /** The page heard the close request and is saving; stops the fallback that
      closes a window whose page no longer answers. */
  ackClose: () => invoke<void>('ack_close'),
  deleteNote: (id: string) => invoke<void>('delete_note', { id }),
  /** The reasoning levels a model offers (detected first if need be). */
  cardEffortOptions: (m: ModelRef) =>
    invoke<CardEffort>('card_effort_options', { providerId: m.provider_id, model: m.model }),
  redetectEffort: (m: ModelRef) =>
    invoke<CardEffort>('redetect_effort', { providerId: m.provider_id, model: m.model }),
  /** Put back the library changes Ask everything made from one answer. */
  undoChanges: (batchId: string) => invoke<void>('undo_changes', { batchId }),
  /** A title made from an untitled note's opening heading/bold line. */
  suggestTitle: (noteId: string, line: string) => invoke<string>('suggest_title', { noteId, line }),
  /** Where the user was reading in a note (UTF-8 byte offset). */
  getNotePosition: (id: string) => invoke<number | null>('get_note_position', { id }),
  setNotePosition: (id: string, offset: number) =>
    invoke<void>('set_note_position', { id, offset }),
  moveNote: (id: string, folderId: string) => invoke<Note>('move_note', { id, folderId }),
  setLastNote: (noteId: string | null) => invoke<void>('set_last_note', { noteId }),
  takeInitialNote: () => invoke<string | null>('take_initial_note'),

  listTags: () => invoke<Tag[]>('list_tags'),
  createTag: (name: string) => invoke<Tag>('create_tag', { name }),
  renameTag: (id: string, name: string) => invoke<void>('rename_tag', { id, name }),
  deleteTag: (id: string) => invoke<void>('delete_tag', { id }),
  tagsForNote: (noteId: string) => invoke<Tag[]>('tags_for_note', { noteId }),
  /** Tag ids per item, keyed `note:{id}` / `source:{id}`. */
  tagsForItems: (items: TagTarget[]) =>
    invoke<Record<string, string[]>>('tags_for_items', { items }),
  editItemTags: (items: TagTarget[], add: string[], remove: string[]) =>
    invoke<void>('edit_item_tags', { items, add, remove }),
  setNoteTags: (noteId: string, tagIds: string[]) =>
    invoke<void>('set_note_tags', { noteId, tagIds }),

  listVersions: (noteId: string) => invoke<VersionMeta[]>('list_versions', { noteId }),
  getVersion: (versionId: string) => invoke<Version>('get_version', { versionId }),
  restoreVersion: (noteId: string, versionId: string) =>
    invoke<Note>('restore_version', { noteId, versionId }),
  snapshotNote: (noteId: string) => invoke<boolean>('snapshot_note', { noteId }),
  saveMilestone: (noteId: string, label: string) =>
    invoke<VersionMeta>('save_milestone', { noteId, label }),
  labelVersion: (versionId: string, label: string | null) =>
    invoke<void>('label_version', { versionId, label }),
  pinVersion: (versionId: string, pinned: boolean) =>
    invoke<void>('pin_version', { versionId, pinned }),

  spellCheck: (words: string[]) => invoke<string[]>('spell_check', { words }),
  spellSuggest: (word: string) => invoke<string[]>('spell_suggest', { word }),
  spellAddWord: (word: string) => invoke<void>('spell_add_word', { word }),
  spellRemoveWord: (word: string) => invoke<void>('spell_remove_word', { word }),
  spellPersonalWords: () => invoke<string[]>('spell_personal_words'),

  listFilingLog: (noteId: string | null) => invoke<FilingEntry[]>('list_filing_log', { noteId }),
  undoFiling: (entryId: string) => invoke<void>('undo_filing', { entryId }),

  /** Notes and sources for the composers' `@` list (never the vault). */
  mentionCandidates: (query: string) => invoke<MentionCandidate[]>('mention_candidates', { query }),
  search: (
    query: string,
    folderId: string | null,
    limit: number | null,
    filters: SearchFilters | null = null
  ) => invoke<SearchResponse>('search', { query, folderId, limit, filters }),
  rebuildIndex: () => invoke<void>('rebuild_index'),
  indexStatus: () => invoke<IndexStatus>('index_status'),
  embeddingStatus: () => invoke<EmbeddingStatus>('embedding_status'),
  /** Delete Bacon's own copy of EmbeddingGemma 2 (never another app's). */
  removeEmbeddingModel: () => invoke<void>('remove_embedding_model'),
  downloadEmbeddingModel: () => invoke<string>('download_embedding_model'),
  cancelDownload: (id: string) => invoke<void>('cancel_download', { id }),

  importFiles: (folderId: string, paths: string[]) =>
    invoke<ImportResult[]>('import_files', { folderId, paths }),
  importWeb: (folderId: string, url: string) =>
    invoke<ImportResult>('import_web', { folderId, url }),
  importText: (folderId: string, title: string, text: string) =>
    invoke<ImportResult>('import_text', { folderId, title, text }),
  listSources: (folderId: string | null, tagId: string | null = null) =>
    invoke<Source[]>('list_sources', { folderId, tagId }),
  getSource: (id: string) => invoke<Source>('get_source', { id }),
  sourceText: (id: string) => invoke<string>('source_text', { id }),
  sourceVisionPending: (id: string) => invoke<number>('source_vision_pending', { id }),
  sourceImage: (id: string) => invoke<string>('source_image', { id }),
  moveSource: (id: string, folderId: string) => invoke<Source>('move_source', { id, folderId }),
  deleteSource: (id: string) => invoke<void>('delete_source', { id }),
  listSourceNotes: (sourceId: string) => invoke<SourceNote[]>('list_source_notes', { sourceId }),
  addSourceNote: (sourceId: string, start: number, end: number, quote: string, body: string) =>
    invoke<SourceNote>('add_source_note', { sourceId, start, end, quote, body }),
  updateSourceNote: (id: string, body: string) => invoke<void>('update_source_note', { id, body }),
  deleteSourceNote: (id: string) => invoke<void>('delete_source_note', { id }),
  /** Turn a source into an editable note in its place; returns the note's id. */
  /** Wipe Bacon's notes (`database`) or everything (`everything`) and restart. */
  resetApp: (kind: 'database' | 'everything') => invoke<void>('reset_app', { kind }),
  /** Open another Bacon window; with a note id, opened on that note. */
  newWindow: (noteId: string | null = null) => invoke<void>('new_window', { noteId }),
  /** Answer this window's right-click: the native item picked, or null. */
  contextMenuChoose: (commandId: number | null) =>
    invoke<void>('context_menu_choose', { commandId }),
  /** Open a web or email link in the browser, brought to the front. */
  openLink: (url: string) => invoke<void>('open_link', { url }),
  convertSourceToNote: (id: string) => invoke<string>('convert_source_to_note', { id }),

  preexportChecks: (noteId: string) => invoke<ExportCheck[]>('preexport_checks', { noteId }),
  exportNoteDocx: (noteId: string, dest: string) =>
    invoke<void>('export_note_docx', { noteId, dest }),
  exportNoteMd: (noteId: string, dest: string) => invoke<void>('export_note_md', { noteId, dest }),
  /** Print the calling window's print layout (`PrintView`) to `dest`. */
  /** Keep a pasted picture (base64); returns the address to write in the note. */
  saveImage: (noteId: string, data: string) => invoke<string>('save_image', { noteId, data }),
  /** A picture as a data URL (a web one is fetched by Rust, on request). */
  loadImage: (url: string) => invoke<string>('load_image', { url }),
  exportPdf: (dest: string, options: PdfOptions) => invoke<void>('export_pdf', { dest, options }),
  exportNoteCsv: (noteId: string, destDir: string) =>
    invoke<string[]>('export_note_csv', { noteId, destDir }),
  lookupReference: (kind: string, value: string) =>
    invoke<Reference[]>('lookup_reference', { kind, value }),
  previewFolderDocx: (folderId: string, includeSubfolders: boolean, order: string) =>
    invoke<FolderExportPreview>('preview_folder_docx', { folderId, includeSubfolders, order }),
  exportFolderDocx: (folderId: string, dest: string, includeSubfolders: boolean, order: string) =>
    invoke<void>('export_folder_docx', { folderId, dest, includeSubfolders, order }),
  exportFolderMd: (folderId: string, destDir: string, includeSubfolders: boolean) =>
    invoke<string[]>('export_folder_md', { folderId, destDir, includeSubfolders }),
  exportFolderCsv: (folderId: string, dest: string) =>
    invoke<void>('export_folder_csv', { folderId, dest }),
  exportSourceText: (sourceId: string, dest: string) =>
    invoke<void>('export_source_text', { sourceId, dest }),

  listThreads: (noteId: string) => invoke<ThreadView[]>('list_threads', { noteId }),
  createThread: (
    noteId: string,
    start: number,
    end: number,
    quote: string,
    userNote: string | null = null
  ) => invoke<ThreadView>('create_thread', { noteId, start, end, quote, userNote }),
  threadHistory: (threadId: string) => invoke<HistoryMessage[]>('thread_history', { threadId }),
  syncThreadAnchors: (noteId: string, anchors: AnchorSync[]) =>
    invoke<void>('sync_thread_anchors', { noteId, anchors }),
  resolveThread: (threadId: string) => invoke<void>('resolve_thread', { threadId }),
  reopenThread: (threadId: string) => invoke<void>('reopen_thread', { threadId }),
  deleteThread: (threadId: string) => invoke<void>('delete_thread', { threadId }),
  sendComment: (threadId: string, message: string) =>
    invoke<void>('send_comment', { threadId, message }),
  acceptSuggestion: (suggestionId: string, replacement: string | null = null) =>
    invoke<Note>('accept_suggestion', { suggestionId, replacement }),
  rejectSuggestion: (suggestionId: string) => invoke<void>('reject_suggestion', { suggestionId }),
  /** Accept / reject every pending change of a partner Revise. */
  acceptRevision: (noteId: string, revisionId: string) =>
    invoke<AcceptedRevision>('accept_revision', { noteId, revisionId }),
  rejectRevision: (noteId: string, revisionId: string) =>
    invoke<void>('reject_revision', { noteId, revisionId }),
  /** Stop a running reply (Ask/folder chat by conversation, a comment by
      thread, the partner by note). */
  stopTurn: (kind: TurnKind, id: string) => invoke<void>('stop_turn', { kind, id }),
  /** Whether an answer is on its way in this Ask or folder conversation. */
  askRunning: (conversationId: string) => invoke<boolean>('ask_running', { conversationId }),
  /** The chats, other than these notes' own, that were sent their text. */
  chatsQuotingNotes: (noteIds: string[]) => invoke<Quoting>('chats_quoting_notes', { noteIds }),
  /** Take back a thread's comments waiting for a model; returns their text. */
  cancelWaitingComments: (threadId: string) =>
    invoke<string>('cancel_waiting_comments', { threadId }),
  insertThreadSlot: (threadId: string, replacement: string) =>
    invoke<Note>('insert_thread_slot', { threadId, replacement }),

  partnerHistory: (noteId: string) => invoke<HistoryMessage[]>('partner_history', { noteId }),
  sendPartner: (noteId: string, message: string, selection: PartnerSelection | null = null) =>
    invoke<void>('send_partner', { noteId, message, selection }),
  /** Write / Revise the note — or, with `asNewNote`, write the piece as a
      separate new note and leave this one as it is. */
  writeWithPartner: (
    noteId: string,
    message: string | null,
    asNewNote = false,
    selection: PartnerSelection | null = null
  ) => invoke<void>('write_with_partner', { noteId, message, asNewNote, selection }),
  /** Critique (`run` false: the brief) or Run critique (`run` true: the memo,
      with the findings marked in the note as comment threads). */
  critiqueWithPartner: (noteId: string, message: string | null, run: boolean) =>
    invoke<void>('critique_with_partner', { noteId, message, run }),
  /** Deep research on the web (minutes long): the report lands in the chat and
      as a note beside this one. Only the question is sent, never the note. */
  researchWithPartner: (noteId: string, question: string, thorough: boolean) =>
    invoke<void>('research_with_partner', { noteId, question, thorough }),
  cancelCritiqueBrief: (noteId: string) => invoke<void>('cancel_critique_brief', { noteId }),
  /** A critique's memo as a note of its own beside this one. */
  saveCritiqueMemo: (noteId: string, text: string) =>
    invoke<Note>('save_critique_memo', { noteId, text }),
  resetPartner: (noteId: string) => invoke<void>('reset_partner', { noteId }),
  /** This partner chat's model and effort; null = the default. */
  partnerSettings: (noteId: string) => invoke<PartnerSettings>('partner_settings', { noteId }),
  setPartnerSettings: (noteId: string, model: ModelRef | null, effort: string | null) =>
    invoke<void>('set_partner_settings', { noteId, model, effort }),
  listAuthorContextNotes: () => invoke<NoteSummary[]>('list_author_context_notes'),
  /** Build or rebuild the style sheet note from the calibration notes. */
  buildStyleSheet: () => invoke<Note>('build_style_sheet'),
  /** Edits recorded since the style sheet was last built. */
  styleEvidenceStatus: () => invoke<number>('style_evidence_status'),

  askContext: () => invoke<AskContext>('ask_context'),
  startConversation: (scopeFolderId: string | null, title: string | null) =>
    invoke<Conversation>('start_conversation', { scopeFolderId, title }),
  listConversations: (scopeFolderId: string | null) =>
    invoke<Conversation[]>('list_conversations', { scopeFolderId }),
  conversationHistory: (conversationId: string) =>
    invoke<HistoryMessage[]>('conversation_history', { conversationId }),
  askSend: (conversationId: string, question: string, focus: AskFocus | null = null) =>
    invoke<void>('ask_send', { conversationId, question, focus }),
  deleteConversation: (conversationId: string) =>
    invoke<void>('delete_conversation', { conversationId }),
  /** Add an answer to the end of an existing note. */
  appendAnswer: (noteId: string, body: string) => invoke<Note>('append_answer', { noteId, body }),
  /** Returns the request as the transcript shows it, with what did not fit. */
  compileSend: (conversationId: string, itemIds: string[]) =>
    invoke<string>('compile_send', { conversationId, itemIds }),
  saveAnswer: (title: string, body: string, folderId: string | null) =>
    invoke<Note>('save_answer', { title, body, folderId }),
  chunkText: (chunkId: string) => invoke<string>('chunk_text', { chunkId }),

  maybeFileNote: (noteId: string) => invoke<FilingOutcome>('maybe_file_note', { noteId }),
  listFilingDecisions: (limit?: number) =>
    invoke<FilingDecision[]>('list_filing_decisions', { limit: limit ?? null }),
  correctFilingDecision: (decisionId: string, folderId: string) =>
    invoke<void>('correct_filing_decision', { decisionId, folderId }),
  refileNote: (noteId: string) => invoke<FilingOutcome>('refile_note', { noteId }),

  getDecisionModelKeySet: () => invoke<boolean>('get_decision_model_key_set'),
  setDecisionModelKey: (apiKey: string | null) =>
    invoke<void>('set_decision_model_key', { apiKey }),
  testDecisionModel: (dialect: string, url: string, apiKey: string | null, model: string | null) =>
    invoke<ProbeResult>('test_decision_model', { dialect, url, apiKey, model }),

  vaultStatus: () => invoke<VaultStatus>('vault_status'),
  vaultEnableEncryption: (password: string) =>
    invoke<VaultStatus>('vault_enable_encryption', { password }),
  vaultDisableEncryption: (password: string) =>
    invoke<VaultStatus>('vault_disable_encryption', { password }),
  vaultChangePassword: (oldPassword: string, newPassword: string) =>
    invoke<VaultStatus>('vault_change_password', { oldPassword, newPassword }),
  vaultUnlock: (password: string) => invoke<VaultStatus>('vault_unlock', { password }),
  vaultLock: () => invoke<VaultStatus>('vault_lock'),

  readSourceVision: (sourceId: string, pageCap: number) =>
    invoke<VisionResult>('read_source_vision', { sourceId, pageCap }),
  draftAltText: (src: string) => invoke<AltDraft>('draft_alt_text', { src }),

  listGenres: () => invoke<GenreInfo[]>('list_genres'),
  sidebarTaxonomy: () => invoke<SidebarTaxonomy>('sidebar_taxonomy'),
  listSubjects: () => invoke<SubjectSummary[]>('list_subjects'),
  createSubject: (name: string, description: string | null = null) =>
    invoke<Subject>('create_subject', { name, description }),
  updateSubjectDescription: (id: string, description: string) =>
    invoke<Subject>('update_subject_description', { id, description }),
  renameSubject: (id: string, name: string) => invoke<Subject>('rename_subject', { id, name }),
  deleteSubject: (id: string) => invoke<void>('delete_subject', { id }),
  mergeSubjects: (sourceId: string, targetId: string) =>
    invoke<void>('merge_subjects', { sourceId, targetId }),
  getItemTaxonomy: (kind: 'note' | 'source', id: string) =>
    invoke<ItemTaxonomy>('get_item_taxonomy', { kind, id }),
  setItemGenre: (
    kind: 'note' | 'source',
    id: string,
    genreId: string,
    schemaType: string | null = null,
    mainEntityType: string | null = null
  ) =>
    invoke<ItemClassification>('set_item_genre', {
      kind,
      id,
      genreId,
      schemaType,
      mainEntityType,
    }),
  addItemSubject: (
    kind: 'note' | 'source',
    id: string,
    subjectId: string,
    isPrimary: boolean | null = null
  ) => invoke<void>('add_item_subject', { kind, id, subjectId, isPrimary }),
  removeItemSubject: (kind: 'note' | 'source', id: string, subjectId: string) =>
    invoke<void>('remove_item_subject', { kind, id, subjectId }),
  setPrimarySubject: (kind: 'note' | 'source', id: string, subjectId: string) =>
    invoke<void>('set_primary_subject', { kind, id, subjectId }),
  confirmItemTaxonomy: (kind: 'note' | 'source', id: string, subjectId: string | null = null) =>
    invoke<void>('confirm_item_taxonomy', { kind, id, subjectId }),
  listFilteredItems: (filter: ItemFilter) =>
    invoke<FilteredItems>('list_filtered_items', { filter }),
  setNoteStyleSample: (id: string, isSample: boolean) =>
    invoke<Note>('set_note_style_sample', { id, isSample }),
  listSmartViews: () => invoke<SmartView[]>('list_smart_views'),
  createSmartView: (name: string, filter: ItemFilter) =>
    invoke<SmartView>('create_smart_view', { name, filter }),
  deleteSmartView: (id: string) => invoke<void>('delete_smart_view', { id }),
  maybeSortNote: (noteId: string) => invoke<string>('maybe_sort_note', { noteId }),
  resortItem: (itemKind: 'note' | 'source', itemId: string) =>
    invoke<ItemTaxonomy>('resort_item', { itemKind, itemId }),
  resortItems: (items: { item_kind: 'note' | 'source'; item_id: string }[]) =>
    invoke<number>('resort_items', { items }),
  listSortingLog: (limit?: number) => invoke<SortingLogEntry[]>('list_sorting_log', { limit }),
  undoSortingEntry: (entryId: string) => invoke<void>('undo_sorting_entry', { entryId }),
  undoSortingBatch: (batchId: string) => invoke<number>('undo_sorting_batch', { batchId }),
  undoSortingToday: () => invoke<number>('undo_sorting_today'),
  getSortingMetrics: () => invoke<SortingMetricsSummary>('get_sorting_metrics'),
  seedSubjects: (names: string[]) => invoke<Subject[]>('seed_subjects', { names }),
  listReviewBatch: (limit?: number) => invoke<ReviewBatchItem[]>('list_review_batch', { limit }),
  migrationPreview: () => invoke<MigrationPreview>('migration_preview'),
  startLibraryMigration: (options: MigrationOptions) =>
    invoke<MigrationSummary>('start_library_migration', { options }),
  cancelLibraryMigration: () => invoke<void>('cancel_library_migration'),
  runSubjectUpkeep: () => invoke<UpkeepSummary>('run_subject_upkeep'),
  listFolderRules: () => invoke<FolderRule[]>('list_folder_rules'),
  createFolderRule: (name: string, folderId: string, filter: ItemFilter) =>
    invoke<FolderRule>('create_folder_rule', { name, folderId, filter }),
  toggleFolderRule: (id: string, enabled: boolean) =>
    invoke<void>('toggle_folder_rule', { id, enabled }),
  deleteFolderRule: (id: string) => invoke<void>('delete_folder_rule', { id }),
  previewFolderGather: (targetFolderName: string, filter: ItemFilter) =>
    invoke<FolderGatherPreview>('preview_folder_gather', { targetFolderName, filter }),
  applyFolderGather: (
    targetFolderName: string,
    targetFolderId: string | null,
    items: GatherTargetItem[],
    createRuleFilter: ItemFilter | null
  ) =>
    invoke<FolderGatherApplied>('apply_folder_gather', {
      targetFolderName,
      targetFolderId,
      items,
      createRuleFilter,
    }),
};

export const onConfigChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen('config://changed', () => cb());
export const onStackStatus = (cb: (s: StackStatus) => void): Promise<UnlistenFn> =>
  listen<StackStatus>('stack://status', (e) => cb(e.payload));
export const onStartupPhase = (cb: (p: StartupPhase) => void): Promise<UnlistenFn> =>
  listen<StartupPhase>('stack://startup-phase', (e) => cb(e.payload));
export const onEngineRestartState = (cb: (s: unknown) => void): Promise<UnlistenFn> =>
  listen('engine://restart-state', (e) => cb(e.payload));
export const onApprovalDecided = (cb: (a: ApprovalDecided) => void): Promise<UnlistenFn> =>
  listen<ApprovalDecided>('approval://decided', (e) => cb(e.payload));
export const onApprovalRequested = (cb: (p: ApprovalPrompt) => void): Promise<UnlistenFn> =>
  listen<ApprovalPrompt>('approval://requested', (e) => cb(e.payload));
export const onApprovalResolved = (cb: (r: ApprovalResolved) => void): Promise<UnlistenFn> =>
  listen<ApprovalResolved>('approval://resolved', (e) => cb(e.payload));
export const onApprovalRulesChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen('approval://rules-changed', () => cb());
/** Streamed text is joined into a few updates a second (`lib/deltas.ts`); the
    end of a reply first hands on what is still waiting. */
const askDeltas = new DeltaChannel();
const commentDeltas = new DeltaChannel();
const partnerDeltas = new DeltaChannel();

async function listenToDeltas<K extends string>(
  event: string,
  channel: DeltaChannel,
  key: K,
  cb: (p: Record<K, string> & { text: string }) => void
): Promise<UnlistenFn> {
  const joined = channel.add((id, text) =>
    cb({ [key]: id, text } as Record<K, string> & { text: string })
  );
  const off = await listen<Record<K, string> & { text: string }>(event, (e) =>
    joined.push(e.payload[key], e.payload.text)
  );
  return () => {
    channel.remove(joined);
    off();
  };
}

export const onDbChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen('db://changed', () => cb());
export const onModelsProgress = (cb: (p: DownloadProgress) => void): Promise<UnlistenFn> =>
  listen<DownloadProgress>('models://progress', (e) => cb(e.payload));
export const onModelsReady = (cb: (p: { path: string }) => void): Promise<UnlistenFn> =>
  listen<{ path: string }>('models://ready', (e) => cb(e.payload));
export const onIndexDone = (cb: (p: unknown) => void): Promise<UnlistenFn> =>
  listen('index://done', (e) => cb(e.payload));
export const onCommentDelta = (
  cb: (p: { thread_id: string; text: string }) => void
): Promise<UnlistenFn> => listenToDeltas('comment://delta', commentDeltas, 'thread_id', cb);
export const onCommentStatus = (cb: (p: CommentStatusEvent) => void): Promise<UnlistenFn> =>
  listen<CommentStatusEvent>('comment://status', (e) => cb(e.payload));
export const onCommentDone = (cb: (p: CommentDone) => void): Promise<UnlistenFn> =>
  listen<CommentDone>('comment://done', (e) => {
    commentDeltas.flush();
    cb(e.payload);
  });
export const onAskDelta = (
  cb: (p: { conversation_id: string; text: string }) => void
): Promise<UnlistenFn> => listenToDeltas('ask://delta', askDeltas, 'conversation_id', cb);
export const onAskStatus = (cb: (p: AskStatusEvent) => void): Promise<UnlistenFn> =>
  listen<AskStatusEvent>('ask://status', (e) => cb(e.payload));
export const onAskDone = (cb: (p: AskDone) => void): Promise<UnlistenFn> =>
  listen<AskDone>('ask://done', (e) => {
    askDeltas.flush();
    cb(e.payload);
  });
export const onPartnerDelta = (
  cb: (p: { note_id: string; text: string }) => void
): Promise<UnlistenFn> => listenToDeltas('partner://delta', partnerDeltas, 'note_id', cb);
export const onPartnerStatus = (cb: (p: PartnerStatusEvent) => void): Promise<UnlistenFn> =>
  listen<PartnerStatusEvent>('partner://status', (e) => cb(e.payload));
export const onPartnerDone = (cb: (p: PartnerDone) => void): Promise<UnlistenFn> =>
  listen<PartnerDone>('partner://done', (e) => {
    partnerDeltas.flush();
    cb(e.payload);
  });
export const onFilingFiled = (cb: (p: FilingFiledEvent) => void): Promise<UnlistenFn> =>
  listen<FilingFiledEvent>('filing://filed', (e) => cb(e.payload));
/** The vault is about to lock: save what is on screen now. */
export const onVaultLocking = (cb: () => void): Promise<UnlistenFn> =>
  listen('vault://locking', () => cb());
export const onVaultChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen('vault://changed', () => cb());
export interface ProviderSwitched {
  from: string;
  to: string;
  reason: string;
}
export const onProviderSwitched = (cb: (p: ProviderSwitched) => void): Promise<UnlistenFn> =>
  listen<ProviderSwitched>('providers://failover', (e) => cb(e.payload));
export const onFilingChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen('filing://changed', () => cb());
export const onMigrationProgress = (cb: (p: MigrationProgressEvent) => void): Promise<UnlistenFn> =>
  listen<MigrationProgressEvent>('migration://progress', (e) => cb(e.payload));
export const onMigrationDone = (cb: (s: MigrationSummary) => void): Promise<UnlistenFn> =>
  listen<MigrationSummary>('migration://done', (e) => cb(e.payload));
export const onSpellcheckChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen('spellcheck://changed', () => cb());
/** A right-click in THIS window (the WebView2 bridge): only this window's. */
export const onContextMenuRequested = (cb: (p: MenuRequest) => void): Promise<UnlistenFn> =>
  getCurrentWebviewWindow().listen<MenuRequest>('context-menu://requested', (e) => cb(e.payload));
export type { Citation };
