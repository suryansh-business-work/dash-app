export { PortalApp, type CustomSections } from './PortalApp.tsx';
export { ApiError, errorMessage, fileUrl, listQuery, moduleApi, orgApi, recordApi, request, requestFile, uploadFile, uploadTo, useApi, withQuery } from './api.ts';
export { canManage, isAdmin, sectionPath, usePortal } from './context.ts';
export * as dates from './dates.ts';
export { currencySymbol, displayValue, formatDate, formatDateTime, formatValue, moneyLabel, orgCurrency } from './format.ts';
// Language (README, "Languages"): `t()` for the texts of a page, and dates and numbers as the organization writes them.
export { msg, t, tn, uiLanguage, uiLocale, type Translated, type UiLanguage, type Vars } from './i18n/texts.ts';
export { countryName, dateText, dateTimeText, formatPattern, numberText, relativeText } from './i18n/formats.ts';
export { offered, useChoices, withSetup, type Choices } from './setup.ts';
export { useDebounced, useParam } from './hooks.ts';
export { MEETING_KINDS, MEETING_LANGUAGES, MEETING_STATUSES, meetingKindLabel } from './meetingKinds.ts';
export { Card, Empty, formatMoney, KeyValues, Loading, Problem, Stat, StatusChip, type Tone } from './kit/display.tsx';
export { act, Line, Lines, Loaded, Page, Side } from './kit/pieces.tsx';
export { clock, dayAfter, dayOf, moment, Picker, RecordChoice, refTitle, Rows, send, useDesk, useOptions, useRecords, type Column } from './kit/desk.tsx';
export { RulesPage, type RulesFormProps, type TypedRules } from './kit/RulesPage.tsx';
export { ChartGrid, SpecChart } from './charts/SpecChart.tsx';
export { FormDialog, type SubmitResult } from './kit/FormDialog.tsx';
export { RevealNumber } from './kit/RevealNumber.tsx';
export { MonthCalendar, type CalendarEvent } from './kit/MonthCalendar.tsx';
export { canMove, descendants, TreeEditor, type TreeNode } from './kit/TreeEditor.tsx';
export { check, zodErrors, type Checked } from './kit/validation.ts';
export { OpenRow } from './kit/OpenRow.tsx';
export { DownloadButton } from './kit/DownloadButton.tsx';
export { DayBars, type DayBar } from './kit/DayBars.tsx';
export { QrCode } from './kit/QrCode.tsx';
export { qrSvg } from './kit/qr.ts';
export { ScrollBox } from './kit/ScrollBox.tsx';
export { PickedFiles, type PickedFile } from './kit/PickedFiles.tsx';
export { Wizard, type WizardStep } from './kit/Wizard.tsx';
export { FieldInput } from './records/FieldInput.tsx';
export { QuickAdd } from './records/QuickAdd.tsx';
export { FileChips } from './records/FileChips.tsx';
export { fileList, initialFormValues } from './fields.ts';
export { RecordDialog } from './records/RecordDialog.tsx';
export { ModuleSection } from './sections/ModuleSection.tsx';
export { SectionHeader } from './sections/SectionHeader.tsx';
export { hiddenText, makeTheme, palettes, paletteOf, theme, themes, tokens, type Density, type Mode, type Palette } from './theme.ts';
export { applyMode, ColorModeProvider, readChoice, resolveMode, useColorMode, type ColorChoice } from './colorMode.tsx';
// Dashboards on a TV and behind a link (README, "Boards").
export { BoardActions } from './boards/BoardActions.tsx';
export { BoardPage } from './boards/BoardPage.tsx';
// An organization's brand (README, "An organization's brand").
export { brandName, useBrand } from './brand/brand.ts';
export { brandPalette, contrast } from './brand/palette.ts';
export { COLOR_THEMES, themePalette, type ColorTheme } from './brand/colorThemes.ts';
export { ThemeToggle } from './shell/ThemeToggle.tsx';
export { NoticeBell, noticesChanged, useNoticesChanged, type Notice, type NoticeFeed } from './shell/NoticeBell.tsx';
export type * from './types.ts';
export { z } from './zod.ts';
export { rules, y } from './yup.ts';
export type { AnySchema, InferType } from 'yup';
export { CodeBlock, LogDetail, LogView, prettyJson, type LogTabs } from './kit/LogView.tsx';
export { addFlowNode, configureFlowNode, connectFlow, FlowEditor, moveFlowNode, removeFlowNode, type FlowEdge, type FlowExit, type FlowGraph, type FlowIssue, type FlowKind, type FlowNode } from './kit/FlowEditor.tsx';
export { TrendChart, type TrendSeries } from './kit/TrendChart.tsx';

// Feedback: confirm dialogs, toasts, polling.
export { ConfirmProvider, useConfirm, useConfirmOrNative, type ConfirmOptions } from './feedback/confirm.tsx';
export { notify, notifyError, notifySuccess, notifyWarning, ToastHost, useNotify, type NotifyOptions, type NotifySeverity } from './feedback/notify.tsx';
export { usePolling, type PollingOptions } from './feedback/usePolling.ts';
// Engine building blocks (core/platform/README.md, "Shared building blocks"): saved views and layouts per person, live
// push, background jobs, the staff directory.
export { asError, useOrgSlug } from './engine/org.ts';
export {
  layoutPath, loadLayout, readCachedLayout, resetLayout, saveLayout, useSavedLayout, writeCachedLayout, type SavedLayout, type StoredLayout,
} from './engine/layouts.ts';
export {
  createView, deleteView, listViews, updateView, useTableViews, viewPath, viewsPath, type TableView, type TableViewPatch, type TableViews,
} from './engine/views.ts';
export { streamPath, subscribeStream, useEventStream, useOrgStream, type RecordEvent, type StreamStatus } from './engine/stream.ts';
export {
  cancelJob, dismissFinishedJobs, dismissJob, getJob, isJobActive, jobPath, jobProcessed, jobsPath, listJobs, mergeJob, retryJob, useJob, useJobs,
  type Job, type JobFailure, type JobsPage, type JobsQuery, type JobsState, type JobStatus,
} from './engine/jobs.ts';
export { searchStaff, staffByEmails, staffPath, useStaffSearch, type StaffMember } from './engine/staff.ts';
// Data table: saved views, columns, bulk select and actions, filters, CSV/Excel export, server paging.
export {
  cellValue, describeFilter, displayText, downloadBlob, exportCell, exportFileName, fetchAllRows, isFilterComplete, isViewState, matchesFilter,
  printHtml, queryRows, readPath, TABLE_PAGE_SIZES, toCsv, toPrintHtml, toXlsx,
  type BulkAction, type ColumnFilter, type ColumnOption, type ColumnType, type DataColumn, type FetchRows, type FilterOp, type SavedView,
  type TablePage, type TableQuery, type TableSelection, type ViewState,
} from './table/model.ts';
export { DataTable, type DataTableProps, type RowTone } from './table/DataTable.tsx';
export { ModuleDataTable, moduleColumns, moduleListQuery, useModuleRows } from './table/moduleTable.tsx';
// Layout: detail pages, URL tabs, drawers, floating windows.
export { FormDrawer, type FormDrawerProps } from './layout/FormDrawer.tsx';
export { useDiscardGuard } from './layout/discard.ts';
export { MoreFields } from './forms/MoreFields.tsx';
export { TAB_PARAM, UrlTabs, useTabParam, type TabItem } from './layout/UrlTabs.tsx';
export { ActionButton, DetailHero, DetailPage, initials, StatTile, type DetailHeroProps, type DetailPageProps } from './layout/DetailPage.tsx';
export { DetailDrawer, PanelBoundary, PanelSection, ShiftingDrawer, type DetailDrawerProps, type ShiftingDrawerProps } from './layout/SideDrawer.tsx';
export { clampRect, FloatingWindow, initialRect, useFloatingFrame, type FloatingWindowProps, type FrameMode, type FrameRect } from './layout/FloatingWindow.tsx';
// Forms (README, "Forms"): React Hook Form with a Yup schema.
export { useWatch } from 'react-hook-form';
export { useSchemaForm, type AnyForm, type FormErrors, type SchemaForm, type SubmitIntent } from './forms/useSchemaForm.ts';
export { Form, FormField, FormProblem, FormScope, FormSubmit, useFormField, useFormScope, type FormFieldState } from './forms/Form.tsx';
export {
  FormAutocomplete, FormCheckbox, FormCheckboxes, FormColor, FormDate, FormDateTime, FormFile, FormMoney, FormNumber, FormPassword, FormPhone, FormRadio,
  FormRecordInput, FormSelect, FormStaff, FormSwitch, FormTags, FormText, FormTime, type FormOption, type FormTextProps,
} from './forms/FormFields.tsx';
export { recordSchema } from './records/recordSchema.ts';
export { coversKey, SectionedForm, sectionErrorCount, type FormSection, type SectionedFormProps } from './forms/SectionedForm.tsx';
export { duplicateRowErrors, FormRows, RepeatingRows, rowErrorsOf, validateRows, type RepeatingRowsProps, type RowHelpers } from './forms/RepeatingRows.tsx';
export { COUNTRY_DIALS, DEFAULT_DIAL, joinPhone, PhoneInput, phoneKey, splitPhone, type PhoneInputProps } from './forms/PhoneInput.tsx';
export { StaffPicker, type StaffPickerProps } from './forms/StaffPicker.tsx';
export {
  canAddGroup, canAddRule, cleanFilter, describeFilterTree, describeRule, emptyFilter, FILTER_LIMITS, isRuleComplete, newRule, operatorsFor,
  type FilterFieldDef, type FilterFieldKind, type FilterGroup, type FilterOperator, type FilterRule, type FilterTree,
} from './forms/filterModel.ts';
export { FilterBuilder, useLiveCount, type FilterBuilderProps } from './forms/FilterBuilder.tsx';
export { ColorField, HEX_COLOR, SliderField } from './forms/ThemeInputs.tsx';
// Editors.
export { mentionsOf, plainTextOf, RichTextEditor, RichTextView, sanitizeHtml, type MentionItem, type RichTextEditorProps } from './editors/RichTextEditor.tsx';
export { CodeEditor, formatJson, formatMarkup, type CodeEditorProps, type CodeLanguage } from './editors/CodeEditor.tsx';
export { HtmlPreview, PREVIEW_WIDTHS, previewDocument, type HtmlPreviewProps, type PreviewDevice } from './editors/HtmlPreview.tsx';
// Dashboards and charts.
export { DashboardGrid, type DashboardGridProps, type DashboardWidget } from './dashboard/DashboardGrid.tsx';
export { CELL_HEIGHT, GRID_COLUMNS, isLayout, resolveLayout, type LayoutItem } from './dashboard/layout.ts';
export { downloadPng } from './dashboard/png.ts';
export { FunnelChart, funnelRows, type FunnelChartProps, type FunnelPhase, type FunnelStage } from './charts/FunnelChart.tsx';
export { PartsChart, partsSummary, type ChartPart, type PartsChartProps } from './charts/PartsChart.tsx';
export { ScoreQuickView, ScoreRing, scoreBand, type ScoreBand, type ScoreFactor, type ScoreQuickViewProps } from './charts/ScoreRing.tsx';
// Calendar, surveys, media, email status, jobs.
export { dueUrgency, EventCalendar, EventDrawer, type CalEvent, type CalendarView, type EventCalendarProps, type Urgency } from './calendar/EventCalendar.tsx';
export { missingAnswers, SurveyStepper, wrongAnswers, type SurveyAnswers, type SurveyQuestion, type SurveySection, type SurveyStepperProps } from './survey/SurveyStepper.tsx';
export { fileSize, ImageLibrary, uploadProblem, type ImageLibraryProps, type LibraryImage } from './media/ImageLibrary.tsx';
export {
  createEmailStatusStore, EMAIL_STATUS_LABEL, EmailStatusBadge, EmailStatusProvider, useEmailStatus, type EmailState, type EmailStatus, type EmailStatusStore,
} from './email/EmailStatus.tsx';
export { JobProgressCard, JobsDrawer, jobCounts, jobStats } from './jobs/JobsDrawer.tsx';
// Deleting many records and the change log (core/platform/README.md).
export { canUndo, undoBulkDelete, useBulkDelete, whichRecords } from './engine/bulk.ts';
export { playTour } from './tours/tours.ts';
export { jobStarted, onRecordsChanged, recordsChanged } from './engine/happened.ts';
export { ImportButton } from './records/ImportList.tsx';
export { ChangeLogButton, ChangeLogDrawer, type FieldChange, type RecordChange } from './records/ChangeLog.tsx';
