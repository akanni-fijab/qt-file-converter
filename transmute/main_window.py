"""Main window and conversion workflow for Transmute."""
from __future__ import annotations

import os
import time
from dataclasses import dataclass, field
from pathlib import Path

from PyQt6.QtCore import QPoint, QSize, Qt, QTimer, QUrl
from PyQt6.QtGui import QDesktopServices, QKeySequence, QShortcut
from PyQt6.QtWidgets import (
    QButtonGroup,
    QFileDialog,
    QFrame,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QMenu,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QStackedWidget,
    QVBoxLayout,
    QWidget,
)

from . import backends as bk
from . import formats as fmt
from . import icons, theme
from .converter import ConversionRunner, ScheduledJob
from .history import FAILED, SUCCESS, HistoryStore
from .widgets import (
    DropZone,
    ElidedLabel,
    FileRow,
    HistoryPage,
    Toast,
    apply_tracking,
    human_size,
    make_button,
    make_chip,
    make_icon_button,
    pluralize,
    repolish,
    set_chip,
    set_icon_color,
    set_prop,
)


@dataclass
class QueueItem:
    uid: int
    path: Path
    fmt: fmt.Format
    size: int
    targets: list[str]
    target: str
    row: FileRow
    status: str = "ready"  # ready | converting | done | failed
    progress: float = 0.0
    output_path: Path | None = None
    error: str = ""


class MainWindow(QMainWindow):
    def __init__(
        self,
        backends: bk.BackendSet | None = None,
        history_store: HistoryStore | None = None,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.backends = backends or bk.detect_backends()
        self.store = history_store or HistoryStore()

        self._items: list[QueueItem] = []
        self._by_uid: dict[int, QueueItem] = {}
        self._next_uid = 0
        self._custom_output_dir: Path | None = None
        self._running = False
        self._batch_uids: list[int] = []
        self._batch_total = 0
        self._batch_success = 0
        self._batch_failed = 0
        self._batch_errors: list[tuple[str, str]] = []
        self._batch_started_at = 0.0
        self._last_dir = Path.home()
        self._toasts: list[Toast] = []
        self._suppress_combo = False

        self.setWindowTitle("Transmute — File Conversion Studio")
        self.setWindowIcon(icons.app_icon())
        self.setMinimumSize(1160, 760)
        self.resize(1320, 860)

        self._runner = ConversionRunner(self.backends, self)
        self._runner.jobStarted.connect(self._on_job_started)
        self._runner.jobProgress.connect(self._on_job_progress)
        self._runner.jobFinished.connect(self._on_job_finished)
        self._runner.batchFinished.connect(self._on_batch_finished)

        central = QWidget()
        central.setObjectName("central")
        self.setCentralWidget(central)
        root = QVBoxLayout(central)
        root.setContentsMargins(0, 0, 0, 0)
        root.setSpacing(0)

        root.addWidget(self._build_header())

        self.stack = QStackedWidget()
        self.convert_page = self._build_convert_page()
        self.history_page = HistoryPage(self.store)
        self.stack.addWidget(self.convert_page)
        self.stack.addWidget(self.history_page)
        root.addWidget(self.stack, 1)

        self.history_page.openConverterRequested.connect(lambda: self._select_tab(0))
        self.history_page.clearRequested.connect(self._clear_history)
        self.history_page.folderRequested.connect(self._open_folder)

        for index, button in enumerate(self.nav_buttons):
            button.toggled.connect(lambda checked, i=index: self._on_nav_toggled(i, checked))

        self._shortcut_open = QShortcut(QKeySequence.StandardKey.Open, self)
        self._shortcut_open.activated.connect(self._choose_files)
        self._shortcut_convert = QShortcut(QKeySequence("Ctrl+Return"), self)
        self._shortcut_convert.activated.connect(self._shortcut_convert_pressed)

        self._update_nav_icons()
        self._switch_tab(0)
        self._refresh_history_views()
        self._refresh_counts_and_destination()
        self._refresh_idle_ui()

    # ==================================================================
    # Header
    # ==================================================================
    def _build_header(self) -> QFrame:
        header = QFrame()
        header.setObjectName("header")
        header.setFixedHeight(68)
        header.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        layout = QHBoxLayout(header)
        layout.setContentsMargins(28, 0, 28, 0)
        layout.setSpacing(14)

        # Brand ------------------------------------------------------------
        brand = QHBoxLayout()
        brand.setSpacing(11)
        logo = QFrame()
        logo.setObjectName("logoMark")
        logo.setFixedSize(40, 40)
        logo.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        logo_layout = QVBoxLayout(logo)
        logo_layout.setContentsMargins(0, 0, 0, 0)
        logo_icon = QLabel()
        logo_icon.setPixmap(icons.pixmap("shuffle", theme.ACCENT_INK, 22, 2.1))
        logo_icon.setAlignment(Qt.AlignmentFlag.AlignCenter)
        logo_layout.addWidget(logo_icon)
        brand.addWidget(logo)

        brand_text = QVBoxLayout()
        brand_text.setSpacing(0)
        brand_name = QLabel("Transmute")
        brand_name.setObjectName("brandName")
        brand_tag = QLabel("FILE CONVERSION STUDIO")
        brand_tag.setObjectName("brandTag")
        apply_tracking(brand_tag, 1.7)
        brand_text.addWidget(brand_name)
        brand_text.addWidget(brand_tag)
        brand.addLayout(brand_text)
        layout.addLayout(brand)
        layout.addStretch(1)

        # Tabs -------------------------------------------------------------
        tabs = QHBoxLayout()
        tabs.setSpacing(4)
        self.nav_group = QButtonGroup(self)
        self.nav_group.setExclusive(True)
        self.convert_nav = QPushButton("Convert")
        self.history_nav = QPushButton("History")
        self.nav_buttons: list[QPushButton] = [self.convert_nav, self.history_nav]
        for button in self.nav_buttons:
            button.setCheckable(True)
            button.setProperty("nav", True)
            button.setCursor(Qt.CursorShape.PointingHandCursor)
            button.setIconSize(QSize(16, 16))
            button.setMinimumHeight(36)
            button.setFocusPolicy(Qt.FocusPolicy.NoFocus)
            self.nav_group.addButton(button)
            tabs.addWidget(button)
        self.convert_nav.setChecked(True)
        self.convert_nav.setToolTip("Convert files (workspace)")
        self.history_nav.setToolTip("Conversion history, stored locally")
        layout.addLayout(tabs)
        layout.addStretch(1)

        # Engine pills -----------------------------------------------------
        engines = QHBoxLayout()
        engines.setSpacing(7)
        engines_label = QLabel("ENGINES")
        engines_label.setObjectName("enginesLabel")
        apply_tracking(engines_label, 1.4)
        engines.addWidget(engines_label)
        engines.addSpacing(2)
        for engine in self.backends.engines:
            pill = self._engine_pill(engine)
            engines.addWidget(pill)
        layout.addLayout(engines)
        return header

    def _engine_pill(self, engine: bk.BackendInfo) -> QFrame:
        pill = QFrame()
        pill.setObjectName("enginePill")
        pill.setProperty("available", engine.available)
        pill.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        pill.setFixedHeight(28)
        pill.setSizePolicy(QSizePolicy.Policy.Fixed, QSizePolicy.Policy.Fixed)
        layout = QHBoxLayout(pill)
        layout.setContentsMargins(9, 0, 11, 0)
        layout.setSpacing(6)
        dot = QLabel()
        dot.setObjectName("engineDot")
        dot.setProperty("available", engine.available)
        dot.setFixedSize(6, 6)
        name = QLabel(engine.name)
        name.setObjectName("engineName")
        layout.addWidget(dot)
        layout.addWidget(name)

        tooltip = engine.tooltip
        if engine.key == "pandoc" and engine.available:
            if self.backends.pdf_engine.available:
                tooltip += f"\nPDF export: {self.backends.pdf_engine.display_version}"
            else:
                tooltip += "\nPDF export unavailable: no PDF engine found."
        pill.setToolTip(tooltip)
        dot.setToolTip(tooltip)
        name.setToolTip(tooltip)
        return pill

    def _update_nav_icons(self) -> None:
        for button, icon_name in ((self.convert_nav, "shuffle"), (self.history_nav, "history")):
            color = theme.ACCENT if button.isChecked() else theme.MUTED
            set_icon_color(button, icon_name, color, 16)

    def _on_nav_toggled(self, index: int, checked: bool) -> None:
        self._update_nav_icons()
        if checked:
            self._switch_tab(index)

    def _select_tab(self, index: int) -> None:
        button = self.nav_buttons[index]
        if button.isChecked():
            self._switch_tab(index)
        else:
            button.setChecked(True)

    def _switch_tab(self, index: int) -> None:
        self.stack.setCurrentIndex(index)
        if index == 1:
            self._refresh_history_views()

    # ==================================================================
    # Convert page
    # ==================================================================
    def _build_convert_page(self) -> QWidget:
        page = QWidget()
        root = QHBoxLayout(page)
        root.setContentsMargins(28, 22, 28, 26)
        root.setSpacing(18)

        left = QVBoxLayout()
        left.setSpacing(14)
        self.drop_zone = DropZone()
        self.drop_zone.filesDropped.connect(self._add_files)
        self.drop_zone.browseRequested.connect(self._choose_files)
        left.addWidget(self.drop_zone)
        self.queue_card = self._build_queue_card()
        left.addWidget(self.queue_card, 1)
        root.addLayout(left, 1)

        sidebar = QWidget()
        sidebar.setFixedWidth(364)
        side_layout = QVBoxLayout(sidebar)
        side_layout.setContentsMargins(0, 0, 0, 0)
        side_layout.setSpacing(16)
        side_layout.addWidget(self._build_destination_card())
        side_layout.addWidget(self._build_convert_card())
        side_layout.addStretch(1)
        root.addWidget(sidebar)
        return page

    def _build_queue_card(self) -> QFrame:
        card = QFrame()
        card.setObjectName("queueCard")
        card.setProperty("card", True)
        card.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        card.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Expanding)
        layout = QVBoxLayout(card)
        layout.setContentsMargins(16, 14, 12, 14)
        layout.setSpacing(8)

        header = QHBoxLayout()
        header.setSpacing(8)
        title = QLabel("Queue")
        title.setObjectName("queueTitle")
        self.queue_count_chip = make_chip("0 FILES", "count", height=22)
        apply_tracking(self.queue_count_chip, 0.4)
        header.addWidget(title)
        header.addWidget(self.queue_count_chip)
        header.addStretch(1)

        self.batch_button = make_button("Set all to", "layers", "ghost", icon_size=14)
        self.batch_button.setToolTip("Apply one target format to every compatible file")
        self.batch_button.clicked.connect(self._show_batch_menu)
        header.addWidget(self.batch_button)

        self.clear_button = make_button("Clear", "trash", "ghost", icon_size=14)
        self.clear_button.setToolTip("Remove every file from the queue")
        self.clear_button.clicked.connect(self._clear_queue)
        header.addWidget(self.clear_button)
        layout.addLayout(header)

        self.queue_scroll = QScrollArea()
        self.queue_scroll.setObjectName("queueScroll")
        self.queue_scroll.setWidgetResizable(True)
        self.queue_scroll.setFrameShape(QFrame.Shape.NoFrame)
        self.queue_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.queue_scroll.setVerticalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAsNeeded)
        self.rows_host = QWidget()
        self.rows_layout = QVBoxLayout(self.rows_host)
        self.rows_layout.setContentsMargins(2, 4, 8, 4)
        self.rows_layout.setSpacing(8)
        self.rows_layout.setAlignment(Qt.AlignmentFlag.AlignTop)
        self.queue_scroll.setWidget(self.rows_host)
        layout.addWidget(self.queue_scroll, 1)
        return card

    def _build_destination_card(self) -> QFrame:
        card = QFrame()
        card.setObjectName("destinationCard")
        card.setProperty("card", True)
        card.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        layout = QVBoxLayout(card)
        layout.setContentsMargins(20, 18, 20, 20)
        layout.setSpacing(10)

        header = QHBoxLayout()
        header.setSpacing(10)
        icon_tile = QFrame()
        icon_tile.setObjectName("cardIconTile")
        icon_tile.setFixedSize(34, 34)
        icon_tile.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        tile_layout = QVBoxLayout(icon_tile)
        tile_layout.setContentsMargins(0, 0, 0, 0)
        folder_icon = QLabel()
        folder_icon.setPixmap(icons.pixmap("folder", theme.ACCENT, 17))
        folder_icon.setAlignment(Qt.AlignmentFlag.AlignCenter)
        tile_layout.addWidget(folder_icon)
        header.addWidget(icon_tile)
        title_col = QVBoxLayout()
        title_col.setSpacing(0)
        title = QLabel("Destination")
        title.setObjectName("sectionTitle")
        subtitle = QLabel("Where converted files land")
        subtitle.setObjectName("helperText")
        title_col.addWidget(title)
        title_col.addWidget(subtitle)
        header.addLayout(title_col)
        header.addStretch(1)
        layout.addLayout(header)

        well = QFrame()
        well.setProperty("well", True)
        well.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        well_layout = QVBoxLayout(well)
        well_layout.setContentsMargins(12, 10, 12, 12)
        well_layout.setSpacing(6)
        top = QHBoxLayout()
        top.setSpacing(8)
        overline = QLabel("ACTIVE DESTINATION")
        overline.setObjectName("overline")
        apply_tracking(overline, 1.2)
        top.addWidget(overline)
        top.addStretch(1)
        self.dest_badge = make_chip("SOURCE", "source", height=20)
        apply_tracking(self.dest_badge, 0.35)
        top.addWidget(self.dest_badge)
        well_layout.addLayout(top)

        self.dest_path_label = QLabel("Source folder (default)")
        self.dest_path_label.setObjectName("destPath")
        self.dest_path_label.setProperty("placeholder", True)
        self.dest_path_label.setWordWrap(True)
        self.dest_path_label.setTextFormat(Qt.TextFormat.PlainText)
        self.dest_path_label.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
        self.dest_path_label.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Preferred)
        well_layout.addWidget(self.dest_path_label)
        layout.addWidget(well)

        self.dest_helper = QLabel("Left unchanged, each file is saved beside its source.")
        self.dest_helper.setObjectName("helperText")
        self.dest_helper.setWordWrap(True)
        layout.addWidget(self.dest_helper)

        buttons = QHBoxLayout()
        buttons.setSpacing(8)
        self.choose_folder_button = make_button("Choose folder", "folder-open", "secondary", icon_size=15)
        self.choose_folder_button.clicked.connect(self._choose_output_dir)
        self.choose_folder_button.setToolTip("Pick a custom output folder with the system directory picker")
        buttons.addWidget(self.choose_folder_button, 1)
        self.reset_folder_button = make_icon_button(
            "rotate-ccw", "Use each source file's folder instead", color=theme.MUTED, button_size=36
        )
        self.reset_folder_button.clicked.connect(self._reset_output_dir)
        self.reset_folder_button.setEnabled(False)
        buttons.addWidget(self.reset_folder_button)
        layout.addLayout(buttons)
        return card

    def _build_convert_card(self) -> QFrame:
        card = QFrame()
        card.setObjectName("convertCard")
        card.setProperty("card", True)
        card.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        layout = QVBoxLayout(card)
        layout.setContentsMargins(20, 18, 20, 18)
        layout.setSpacing(9)

        title = QLabel("Convert")
        title.setObjectName("sectionTitle")
        layout.addWidget(title)

        summary = QHBoxLayout()
        summary.setSpacing(8)
        summary_col = QVBoxLayout()
        summary_col.setSpacing(1)
        self.summary_title = QLabel("Ready when you are")
        self.summary_title.setObjectName("summaryTitle")
        self.summary_meta = QLabel("Add files to get started")
        self.summary_meta.setObjectName("summaryMeta")
        self.summary_meta.setWordWrap(True)
        summary_col.addWidget(self.summary_title)
        summary_col.addWidget(self.summary_meta)
        summary.addLayout(summary_col, 1)
        self.percent_label = QLabel("0%")
        self.percent_label.setObjectName("progressPercent")
        self.percent_label.setAlignment(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)
        summary.addWidget(self.percent_label, 0, Qt.AlignmentFlag.AlignTop)
        layout.addLayout(summary)

        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 1000)
        self.progress_bar.setValue(0)
        self.progress_bar.setTextVisible(False)
        self.progress_bar.setFixedHeight(10)
        self.progress_bar.setProperty("state", "idle")
        layout.addWidget(self.progress_bar)

        status_row = QHBoxLayout()
        status_row.setSpacing(8)
        self.progress_status = ElidedLabel("Waiting for files", Qt.TextElideMode.ElideRight)
        self.progress_status.setObjectName("progressStatus")
        self.progress_detail = QLabel("")
        self.progress_detail.setObjectName("progressDetail")
        self.progress_detail.setAlignment(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)
        status_row.addWidget(self.progress_status, 1)
        status_row.addWidget(self.progress_detail)
        layout.addLayout(status_row)

        self.error_banner = QFrame()
        self.error_banner.setObjectName("errorBanner")
        self.error_banner.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        banner_layout = QHBoxLayout(self.error_banner)
        banner_layout.setContentsMargins(11, 9, 11, 9)
        banner_layout.setSpacing(8)
        banner_icon = QLabel()
        banner_icon.setPixmap(icons.pixmap("alert-triangle", theme.DANGER, 16))
        banner_icon.setFixedSize(18, 18)
        banner_layout.addWidget(banner_icon, 0, Qt.AlignmentFlag.AlignTop)
        banner_text = QVBoxLayout()
        banner_text.setSpacing(2)
        self.error_title = QLabel("")
        self.error_title.setObjectName("errorTitle")
        self.error_detail = QLabel("")
        self.error_detail.setObjectName("errorDetail")
        self.error_detail.setWordWrap(True)
        banner_text.addWidget(self.error_title)
        banner_text.addWidget(self.error_detail)
        banner_layout.addLayout(banner_text, 1)
        self.error_banner.setVisible(False)
        layout.addWidget(self.error_banner)

        layout.addSpacing(2)
        self.convert_button = make_button("Add files to convert", "zap", "primary", size="large", icon_size=17)
        self.convert_button.setMinimumHeight(48)
        self.convert_button.clicked.connect(self._on_convert_clicked)
        layout.addWidget(self.convert_button)

        # Quick shortcut to the destination once at least one file is done.
        self.open_output_button = make_button("Open output folder", "folder-open", "secondary", icon_size=15)
        self.open_output_button.setMinimumHeight(38)
        self.open_output_button.setToolTip("Open the folder containing converted files")
        self.open_output_button.clicked.connect(self._open_output_folder)
        self.open_output_button.setVisible(False)
        layout.addWidget(self.open_output_button)

        footnote = QHBoxLayout()
        footnote.setSpacing(6)
        footnote.addStretch(1)
        shield = QLabel()
        shield.setPixmap(icons.pixmap("shield-check", theme.FAINT, 13))
        shield.setFixedSize(14, 14)
        note = QLabel("Existing files are never overwritten.")
        note.setObjectName("footnote")
        footnote.addWidget(shield)
        footnote.addWidget(note)
        footnote.addStretch(1)
        layout.addLayout(footnote)
        return card

    # ==================================================================
    # Queue and destination presentation
    # ==================================================================
    def _item(self, uid: int) -> QueueItem | None:
        return self._by_uid.get(uid)

    def _actionable_items(self) -> list[QueueItem]:
        return [item for item in self._items if item.status in ("ready", "failed")]

    def _set_progress_bar_state(self, state: str) -> None:
        set_prop(self.progress_bar, "state", state)

    def _show_error_banner(self, title: str, detail: str, tooltip: str = "") -> None:
        self.error_title.setText(title)
        compact = " ".join(detail.split())
        if len(compact) > 190:
            compact = compact[:189].rstrip() + "…"
        self.error_detail.setText(compact)
        self.error_banner.setToolTip(tooltip or detail)
        self.error_banner.setVisible(True)

    def _hide_error_banner(self) -> None:
        self.error_banner.setVisible(False)
        self.error_banner.setToolTip("")

    def _refresh_counts_and_destination(self) -> None:
        count = len(self._items)
        self.queue_count_chip.setText(f"{count} FILE" if count == 1 else f"{count} FILES")
        has_items = count > 0
        self.queue_card.setVisible(has_items)
        self.drop_zone.set_compact(has_items)
        self.batch_button.setEnabled(has_items and not self._running)
        self.clear_button.setEnabled(has_items and not self._running)
        self._refresh_destination()

    def _refresh_destination(self) -> None:
        custom = self._custom_output_dir
        if custom is not None:
            text = str(custom)
            helper = "Custom folder selected — every converted file is saved here."
            tooltip = text
            placeholder = False
            badge_text, badge_kind = "CUSTOM", "custom"
        elif not self._items:
            text = "Source folder (default)"
            helper = "Left unchanged, each file is saved beside its source."
            tooltip = "Converted files are saved beside their source file."
            placeholder = True
            badge_text, badge_kind = "SOURCE", "source"
        else:
            dirs: list[Path] = []
            seen: set[str] = set()
            for item in self._items:
                key = str(item.path.parent)
                if key not in seen:
                    seen.add(key)
                    dirs.append(item.path.parent)
            if len(dirs) == 1:
                text = str(dirs[0])
                helper = "Default destination — the file stays beside its source."
            else:
                lines = ["Each source file's folder:"] + [str(d) for d in dirs[:2]]
                if len(dirs) > 2:
                    lines.append(f"+ {len(dirs) - 2} more folder{'s' if len(dirs) - 2 != 1 else ''}")
                text = "\n".join(lines)
                helper = f"Default destination — {pluralize(len(dirs), 'source folder')} in use."
            tooltip = "\n".join(str(d) for d in dirs)
            placeholder = False
            badge_text, badge_kind = "SOURCE", "source"

        self.dest_path_label.setText(text)
        set_prop(self.dest_path_label, "placeholder", placeholder)
        self.dest_path_label.setToolTip(tooltip)
        self.dest_helper.setText(helper)
        self.dest_helper.setToolTip(tooltip)
        set_chip(self.dest_badge, badge_text, badge_kind)
        self.reset_folder_button.setEnabled(custom is not None and not self._running)

    def _refresh_action_button(self) -> None:
        actionable = self._actionable_items()
        failed_only = bool(actionable) and all(item.status == "failed" for item in actionable)

        if not self._items:
            text = "Add files to convert"
            icon_name, icon_color = "zap", "#5D8B85"
            enabled = False
        elif not actionable:
            text = "All converted"
            icon_name, icon_color = "check-circle", "#5D8B85"
            enabled = False
        elif failed_only:
            text = f"Retry {pluralize(len(actionable), 'failed file')}"
            icon_name, icon_color = "rotate-ccw", theme.ACCENT_INK
            enabled = True
        else:
            text = f"Convert {pluralize(len(actionable), 'file')}"
            icon_name, icon_color = "zap", theme.ACCENT_INK
            enabled = True

        self.convert_button.setProperty("variant", "primary")
        self.convert_button.setText(text)
        set_icon_color(self.convert_button, icon_name, icon_color, 17)
        self.convert_button.setEnabled(enabled)
        self.convert_button.setToolTip("Start conversion (Ctrl+Return)")
        repolish(self.convert_button)
        self._refresh_open_output_button()

    def _refresh_open_output_button(self) -> None:
        done = [item for item in self._items if item.status == "done" and item.output_path is not None]
        visible = bool(done) and not self._running
        self.open_output_button.setVisible(visible)
        if done:
            folder = self._custom_output_dir or done[-1].output_path.parent
            self.open_output_button.setToolTip(f"Open output folder\n{folder}")

    def _open_output_folder(self) -> None:
        done = [item for item in self._items if item.status == "done" and item.output_path is not None]
        if not done:
            return
        if self._custom_output_dir is not None:
            self._open_folder(self._custom_output_dir)
        else:
            self._open_folder(done[-1].output_path.parent)

    def _refresh_idle_ui(self) -> None:
        """Reset the summary card to a neutral, idle presentation based on the queue."""
        if self._running:
            return
        self._hide_error_banner()
        self._set_progress_bar_state("idle")
        self._refresh_action_button()

        if not self._items:
            self.progress_bar.setValue(0)
            self.percent_label.setText("0%")
            self.summary_title.setText("Ready when you are")
            self.summary_meta.setText("Add files to get started")
            self.progress_status.set_full_text("Waiting for files")
            self.progress_detail.setText("")
            return

        actionable = self._actionable_items()
        done_count = sum(1 for item in self._items if item.status == "done")

        if actionable:
            total_size = sum(item.size for item in actionable)
            self.progress_bar.setValue(0)
            self.percent_label.setText("0%")
            self.summary_title.setText("Ready to convert")
            meta = f"{pluralize(len(actionable), 'file')}  ·  {human_size(total_size)}"
            if done_count:
                meta += f"  ·  {done_count} already done"
            self.summary_meta.setText(meta)
            if all(item.status == "failed" for item in actionable):
                self.progress_status.set_full_text("Adjust targets or try again")
            else:
                self.progress_status.set_full_text("Review targets, then start the conversion")
            self.progress_detail.setText("")
        else:
            self.progress_bar.setValue(1000)
            self.percent_label.setText("100%")
            self._set_progress_bar_state("done")
            self.summary_title.setText("All done")
            self.summary_meta.setText(f"{pluralize(done_count, 'file')} converted")
            self.progress_status.set_full_text("Saved to your destination")
            self.progress_detail.setText(f"{done_count} / {done_count}")

    def _invalidate_results(self) -> None:
        for item in self._items:
            if item.status in ("done", "failed"):
                item.status = "ready"
                item.progress = 0.0
                item.error = ""
                item.output_path = None
                item.row.set_state("ready")

    def _refresh_history_views(self) -> None:
        self.history_page.reload()
        count = self.history_page.stat_total.value_label.text().replace(",", "")
        try:
            total = int(count)
        except ValueError:
            total = 0
        if total > 0:
            self.history_nav.setText(f"History  ·  {total:,}")
        else:
            self.history_nav.setText("History")

    # ==================================================================
    # Adding, editing and removing queue items
    # ==================================================================
    def _file_dialog_filter(self) -> str:
        def group(category: str) -> str:
            exts: list[str] = []
            for f in fmt.FORMATS.values():
                if f.can_input and f.category == category:
                    exts.extend(f"*.{ext}" for ext in f.extensions)
            return " ".join(sorted(set(exts)))

        all_exts = " ".join(f"*.{ext}" for ext in fmt.supported_input_extensions())
        return ";;".join(
            [
                f"All supported files ({all_exts})",
                f"Images ({group(fmt.IMAGE)})",
                f"Audio ({group(fmt.AUDIO)})",
                f"Video ({group(fmt.VIDEO)})",
                f"Documents ({group(fmt.DOCUMENT)})",
                "All files (*)",
            ]
        )

    def _choose_files(self) -> None:
        if self._running:
            self._show_toast(
                "info",
                "Conversion in progress",
                "Wait for this batch to finish or cancel it before adding more files.",
            )
            return
        start_dir = self._custom_output_dir or self._last_dir
        if not start_dir.exists():
            start_dir = Path.home()
        files, _selected_filter = QFileDialog.getOpenFileNames(
            self,
            "Choose files to convert",
            str(start_dir),
            self._file_dialog_filter(),
        )
        if files:
            self._last_dir = Path(files[0]).parent
            self._add_files(files)

    def _add_files(self, paths: list[str]) -> None:
        if self._running:
            self._show_toast(
                "info",
                "Conversion in progress",
                "Wait for this batch to finish or cancel it before adding more files.",
            )
            return

        existing = {str(item.path.resolve()) for item in self._items}
        rejected: list[tuple[str, str]] = []
        duplicates = 0
        added = 0
        first_added_dir: Path | None = None

        for raw in paths:
            path = Path(raw)
            name = path.name or raw
            try:
                if not path.exists():
                    rejected.append((name, "file no longer exists"))
                    continue
                if path.is_dir():
                    rejected.append((name, "folders aren't supported — drop files instead"))
                    continue
                resolved = str(path.resolve())
            except OSError as exc:
                rejected.append((name, str(exc)))
                continue

            if resolved in existing:
                duplicates += 1
                continue

            file_format = fmt.format_for_path(path)
            if file_format is None:
                ext = path.suffix.lower() or "no extension"
                if ext == ".pdf":
                    rejected.append((name, "PDF is output-only and can't be used as a source file"))
                else:
                    rejected.append((name, f"{ext} isn't a supported input format"))
                continue

            missing = self.backends.missing_backend_for(file_format.id)
            if missing:
                rejected.append((name, f"{missing} isn't installed"))
                continue

            targets = self.backends.targets_for(file_format.id)
            if not targets:
                rejected.append((name, "no conversion targets are available for this file"))
                continue

            try:
                size = path.stat().st_size
            except OSError:
                size = 0
            initial_target = fmt.preferred_target(file_format.id, targets) or targets[0]
            uid = self._next_uid
            self._next_uid += 1

            row = FileRow(path, file_format, size, targets, initial_target)
            row.targetChanged.connect(lambda target_id, item_uid=uid: self._on_row_target_changed(item_uid, target_id))
            row.removeRequested.connect(lambda item_uid=uid: self._remove_item(item_uid))
            row.openFolderRequested.connect(lambda item_uid=uid: self._open_item_folder(item_uid))

            item = QueueItem(
                uid=uid,
                path=path,
                fmt=file_format,
                size=size,
                targets=targets,
                target=initial_target,
                row=row,
            )
            self._items.append(item)
            self._by_uid[uid] = item
            self.rows_layout.addWidget(row)
            existing.add(resolved)
            added += 1
            if first_added_dir is None:
                first_added_dir = path.parent

        if added:
            self._last_dir = first_added_dir or self._last_dir
            self._refresh_counts_and_destination()
            self._refresh_idle_ui()
            self.queue_scroll.verticalScrollBar().setValue(self.queue_scroll.verticalScrollBar().maximum())

        if rejected:
            details = "; ".join(f"{name} — {reason}" for name, reason in rejected[:3])
            if len(rejected) > 3:
                details += f"; … and {len(rejected) - 3} more"
            self._show_toast("error", f"Couldn't add {pluralize(len(rejected), 'file')}", details, 8500)
        elif added == 0 and duplicates:
            self._show_toast("info", "Already in queue", f"{pluralize(duplicates, 'file')} already in the queue.")

    def _on_row_target_changed(self, uid: int, target: str) -> None:
        if self._suppress_combo or self._running:
            return
        item = self._item(uid)
        if item is None or target not in item.targets:
            return
        if item.target == target and item.status == "ready":
            return
        item.target = target
        if item.status in ("done", "failed"):
            item.status = "ready"
            item.progress = 0.0
            item.error = ""
            item.output_path = None
            item.row.set_state("ready")
        self._refresh_idle_ui()

    def _remove_item(self, uid: int) -> None:
        if self._running:
            return
        item = self._item(uid)
        if item is None:
            return
        self._items.remove(item)
        self._by_uid.pop(uid, None)
        item.row.setParent(None)
        item.row.deleteLater()
        self._refresh_counts_and_destination()
        self._refresh_idle_ui()

    def _clear_queue(self) -> None:
        if self._running:
            return
        for item in self._items:
            item.row.setParent(None)
            item.row.deleteLater()
        self._items.clear()
        self._by_uid.clear()
        self._refresh_counts_and_destination()
        self._refresh_idle_ui()

    # ==================================================================
    # Batch target menu
    # ==================================================================
    def _show_batch_menu(self) -> None:
        if self._running or not self._items:
            return
        union: set[str] = set()
        for item in self._items:
            union.update(item.targets)
        if not union:
            return

        menu = QMenu(self)
        groups: list[tuple[str, list[str]]] = []
        for category in (fmt.IMAGE, fmt.AUDIO, fmt.VIDEO, fmt.DOCUMENT):
            targets = [f.id for f in fmt.FORMATS.values() if f.can_output and f.category == category and f.id in union]
            if targets:
                groups.append((category, targets))

        for group_index, (category, targets) in enumerate(groups):
            if group_index > 0:
                menu.addSeparator()
            header_action = menu.addAction(f"{fmt.category_label(category).upper()} FORMATS")
            header_action.setEnabled(False)
            for target in targets:
                action = menu.addAction(fmt.FORMATS[target].label)
                action.triggered.connect(lambda _checked=False, t=target: self._apply_batch_target(t))

        pos = self.batch_button.mapToGlobal(QPoint(0, self.batch_button.height() + 6))
        menu.exec(pos)
        menu.deleteLater()

    def _apply_batch_target(self, target: str) -> None:
        if self._running or target not in fmt.FORMATS:
            return
        changed = 0
        compatible = 0
        skipped = 0
        self._suppress_combo = True
        try:
            for item in self._items:
                if target not in item.targets:
                    skipped += 1
                    continue
                compatible += 1
                if item.target == target:
                    continue
                item.target = target
                item.row.combo.blockSignals(True)
                index = item.row.combo.findData(target)
                if index >= 0:
                    item.row.combo.setCurrentIndex(index)
                item.row.combo.blockSignals(False)
                if item.status in ("done", "failed"):
                    item.status = "ready"
                    item.progress = 0.0
                    item.error = ""
                    item.output_path = None
                    item.row.set_state("ready")
                changed += 1
        finally:
            self._suppress_combo = False

        self._refresh_idle_ui()
        label = fmt.FORMATS[target].label
        if changed:
            message = f"{pluralize(changed, 'compatible file')} set to {label}."
            if skipped:
                message += f" {pluralize(skipped, 'file')} left unchanged."
            self._show_toast("success", "Batch target applied", message)
        elif compatible:
            message = f"Compatible files already use {label}."
            if skipped:
                message += f" {pluralize(skipped, 'file')} not compatible."
            self._show_toast("info", "Already set", message)
        else:
            self._show_toast("info", "No compatible files", f"None of the queued files can be converted to {label}.")

    # ==================================================================
    # Destination
    # ==================================================================
    def _choose_output_dir(self) -> None:
        if self._running:
            return
        start = self._custom_output_dir
        if start is None:
            start = self._items[0].path.parent if self._items else Path.home()
        selected = QFileDialog.getExistingDirectory(
            self,
            "Choose output folder",
            str(start),
            QFileDialog.Option.ShowDirsOnly | QFileDialog.Option.DontResolveSymlinks,
        )
        if not selected:
            return
        new_dir = Path(selected)
        if self._custom_output_dir == new_dir:
            return
        self._custom_output_dir = new_dir
        self._invalidate_results()
        self._refresh_counts_and_destination()
        self._refresh_idle_ui()
        self._show_toast("info", "Destination updated", f"Converted files will be saved to {new_dir}.")

    def _reset_output_dir(self) -> None:
        if self._running or self._custom_output_dir is None:
            return
        self._custom_output_dir = None
        self._invalidate_results()
        self._refresh_counts_and_destination()
        self._refresh_idle_ui()

    # ==================================================================
    # Running conversions
    # ==================================================================
    def _shortcut_convert_pressed(self) -> None:
        if not self._running:
            self._on_convert_clicked()

    def _on_convert_clicked(self) -> None:
        if self._running:
            self._runner.cancel()
            self.convert_button.setEnabled(False)
            self.convert_button.setText("Cancelling…")
            return
        self._start_conversion()

    def _destination_for(self, item: QueueItem) -> Path:
        return self._custom_output_dir if self._custom_output_dir is not None else item.path.parent

    def _start_conversion(self) -> None:
        actionable = self._actionable_items()
        if not actionable or self._running:
            return

        reserved: set[str] = set()
        scheduled: list[ScheduledJob] = []

        # Validate every destination before touching the queue so the batch
        # either starts cleanly or not at all.
        for dest in {self._destination_for(item) for item in actionable}:
            try:
                dest.mkdir(parents=True, exist_ok=True)
            except OSError as exc:
                self._show_toast("error", "Can't use that destination folder", str(exc), 8500)
                return
            if not os.access(dest, os.W_OK | os.X_OK):
                self._show_toast("error", "Destination isn't writable", f"Choose another folder instead of {dest}.", 8500)
                return

        for item in actionable:
            dest_dir = self._destination_for(item)
            output = bk.unique_output_path(dest_dir, item.path.stem, item.target, reserved)
            reserved.add(bk.path_key(output))
            job = bk.ConversionJob(
                source=item.path,
                source_fmt=item.fmt.id,
                target=item.target,
                output=output,
                temp=bk.make_temp_path(output),
            )
            scheduled.append(ScheduledJob(item.uid, job))

        if not scheduled:
            return

        for item in actionable:
            item.status = "ready"
            item.progress = 0.0
            item.error = ""
            item.output_path = None
            item.row.set_state("ready")

        self._running = True
        self._batch_uids = [job.uid for job in scheduled]
        self._batch_total = len(scheduled)
        self._batch_success = 0
        self._batch_failed = 0
        self._batch_errors = []
        self._batch_started_at = time.monotonic()

        self._hide_error_banner()
        self._set_progress_bar_state("idle")
        self.progress_bar.setValue(0)
        self.percent_label.setText("0%")
        self.summary_title.setText("Converting…")
        self.summary_meta.setText(f"{pluralize(self._batch_total, 'file')} queued")
        self.progress_status.set_full_text("Starting conversion…")
        self.progress_detail.setText(f"0 / {self._batch_total}")
        self._apply_running_ui(True)

        try:
            self._runner.start(scheduled)
        except Exception as exc:  # defensive: never leave the UI stuck
            self._running = False
            self._batch_uids = []
            self._apply_running_ui(False)
            self._refresh_idle_ui()
            self._show_toast("error", "Couldn't start conversion", str(exc), 8500)

    def _apply_running_ui(self, running: bool) -> None:
        if running:
            self.drop_zone.set_locked(True)
            self.open_output_button.setVisible(False)
            self.choose_folder_button.setEnabled(False)
            self.reset_folder_button.setEnabled(False)
            self.batch_button.setEnabled(False)
            self.clear_button.setEnabled(False)
            for item in self._items:
                item.row.combo.setEnabled(False)
                if item.status != "done":
                    item.row.action_button.setEnabled(False)
            self.convert_button.setProperty("variant", "danger")
            self.convert_button.setText("Cancel conversion")
            self.convert_button.setEnabled(True)
            self.convert_button.setToolTip("Stop the current conversion")
            set_icon_color(self.convert_button, "x", theme.DANGER_SOFT, 17)
            repolish(self.convert_button)
            return

        self.drop_zone.set_locked(False)
        self.choose_folder_button.setEnabled(True)
        self.reset_folder_button.setEnabled(self._custom_output_dir is not None)
        has_items = bool(self._items)
        self.batch_button.setEnabled(has_items)
        self.clear_button.setEnabled(has_items)
        for item in self._items:
            item.row.combo.setEnabled(item.status in ("ready", "failed"))
            if item.status in ("ready", "failed"):
                item.row.action_button.setEnabled(True)
            elif item.status == "done":
                item.row.action_button.setEnabled(True)
        self._refresh_destination()
        self._refresh_action_button()

    def _update_overall_progress(self) -> None:
        if not self._batch_uids:
            return
        total = max(1, len(self._batch_uids))
        units = 0.0
        for uid in self._batch_uids:
            item = self._item(uid)
            if item is None:
                continue
            if item.status in ("done", "failed"):
                units += 1.0
            elif item.status == "converting":
                units += max(0.0, min(1.0, item.progress))
        ratio = max(0.0, min(1.0, units / total))
        self.progress_bar.setValue(int(round(ratio * 1000)))
        self.percent_label.setText(f"{int(round(ratio * 100))}%")

    def _on_job_started(self, uid: int) -> None:
        item = self._item(uid)
        if item is None:
            return
        item.status = "converting"
        item.progress = 0.0
        item.error = ""
        item.output_path = None
        item.row.set_state("converting", progress=0.0)
        finished = self._batch_success + self._batch_failed
        position = min(finished + 1, self._batch_total)
        target_label = fmt.FORMATS[item.target].label
        self.progress_status.set_full_text(f"Converting {item.path.name}  →  {target_label}")
        self.progress_detail.setText(f"{position} / {self._batch_total}")
        self.summary_meta.setText(f"{finished} of {self._batch_total} finished")
        self._update_overall_progress()

    def _on_job_progress(self, uid: int, fraction: float) -> None:
        item = self._item(uid)
        if item is None or item.status != "converting":
            return
        item.progress = fraction
        item.row.update_progress(fraction)
        self._update_overall_progress()

    def _on_job_finished(
        self,
        uid: int,
        success: bool,
        output_path: str,
        error: str,
        duration_ms: int,
        cancelled: bool,
    ) -> None:
        item = self._item(uid)
        if item is None:
            return
        output = Path(output_path) if output_path else None

        if cancelled:
            item.status = "ready"
            item.progress = 0.0
            item.error = ""
            item.output_path = None
            item.row.set_state("ready")
            return

        if success and output is not None:
            item.status = "done"
            item.progress = 1.0
            item.error = ""
            item.output_path = output
            item.row.set_state("done", output_path=output)
            self._batch_success += 1
            try:
                output_size = output.stat().st_size
            except OSError:
                output_size = 0
            self._record_history(
                item,
                output,
                SUCCESS,
                error="",
                duration_ms=duration_ms,
                output_size=output_size,
            )
        else:
            item.status = "failed"
            item.progress = 1.0
            item.error = error or "Conversion failed."
            item.output_path = output
            item.row.set_state("failed", error=item.error, output_path=output)
            self._batch_failed += 1
            self._batch_errors.append((item.path.name, item.error))
            self._record_history(
                item,
                output,
                FAILED,
                error=item.error,
                duration_ms=duration_ms,
                output_size=0,
            )

        self._update_overall_progress()
        self.summary_meta.setText(
            f"{self._batch_success + self._batch_failed} of {self._batch_total} finished"
        )
        self._refresh_history_views()

    def _record_history(
        self,
        item: QueueItem,
        output: Path | None,
        status: str,
        *,
        error: str,
        duration_ms: int,
        output_size: int,
    ) -> None:
        try:
            self.store.record(
                source_path=item.path,
                source_format=item.fmt.id,
                target_format=item.target,
                output_path=output if output is not None else "",
                status=status,
                error=error,
                duration_ms=duration_ms,
                output_size=output_size,
            )
        except Exception as exc:  # history must never break a conversion
            QTimer.singleShot(
                0,
                lambda: self._show_toast("error", "History couldn't be saved", str(exc), 7000),
            )

    def _on_batch_finished(self, succeeded: int, failed: int, cancelled_count: int, was_cancelled: bool) -> None:
        total = self._batch_total
        elapsed = max(0.0, time.monotonic() - self._batch_started_at)
        self._running = False

        if was_cancelled:
            for uid in self._batch_uids:
                item = self._item(uid)
                if item is not None and item.status == "converting":
                    item.status = "ready"
                    item.progress = 0.0
                    item.error = ""
                    item.output_path = None
                    item.row.set_state("ready")
            self._update_overall_progress()
            finished = succeeded + failed
            self._set_progress_bar_state("idle")
            self.summary_title.setText("Conversion cancelled")
            if finished:
                self.summary_meta.setText(f"{finished} of {total} files finished before stopping")
                self.progress_status.set_full_text("Cancelled — the remaining files are still queued")
            else:
                self.summary_meta.setText("No files were converted")
                self.progress_status.set_full_text("Cancelled — your queue is untouched")
            self.progress_detail.setText(f"{finished} / {total}")
            if failed:
                first_name, first_error = self._batch_errors[0]
                details = f"{first_name}: {first_error}"
                if failed > 1:
                    details += f"  (+{failed - 1} more)"
                self._show_error_banner(f"{pluralize(failed, 'file')} failed before cancelling", details)
            else:
                self._hide_error_banner()
            self._batch_uids = []
            self._batch_total = 0
            self._apply_running_ui(False)
            self._refresh_history_views()
            if finished:
                message = f"{finished} of {total} files finished. The rest are still queued."
            else:
                message = "No files were converted. Your queue is untouched."
            self._show_toast("info", "Conversion cancelled", message)
            return

        self.progress_bar.setValue(1000)
        self.percent_label.setText("100%")
        self.progress_detail.setText(f"{succeeded + failed} / {total}")

        total_output_size = 0
        for uid in self._batch_uids:
            item = self._item(uid)
            if item is not None and item.status == "done" and item.output_path is not None:
                try:
                    total_output_size += item.output_path.stat().st_size
                except OSError:
                    pass

        if failed == 0:
            self._set_progress_bar_state("done")
            self._hide_error_banner()
            self.summary_title.setText("All done")
            meta = f"{pluralize(succeeded, 'file')} converted  ·  {human_size(total_output_size)}"
            self.summary_meta.setText(meta)
            if self._custom_output_dir is not None:
                self.progress_status.set_full_text(f"Saved to {self._custom_output_dir}")
            else:
                self.progress_status.set_full_text("Saved beside the source files")
            self._show_toast(
                "success",
                "Conversion complete",
                f"{pluralize(succeeded, 'file')} converted successfully.",
            )
        else:
            self._set_progress_bar_state("error")
            self.summary_title.setText(f"{succeeded} of {total} converted" if succeeded else "Conversion failed")
            meta = f"{pluralize(failed, 'file')} couldn't be converted"
            if succeeded:
                meta += f"  ·  {pluralize(succeeded, 'file')} saved"
            self.summary_meta.setText(meta)
            self.progress_status.set_full_text("Finished with errors — failed files stay in the queue")
            first_name, first_error = self._batch_errors[0]
            details = f"{first_name}: {first_error}"
            if failed > 1:
                details += f"  (+{failed - 1} more — see the queue or History)"
            full_tooltip = "\n".join(f"{name}: {err}" for name, err in self._batch_errors)
            self._show_error_banner(f"{pluralize(failed, 'file')} couldn't be converted", details, full_tooltip)
            toast_message = f"{first_name}: {first_error}"
            if failed > 1:
                toast_message = f"{failed} of {total} files failed. First error — {toast_message}"
            if len(toast_message) > 300:
                toast_message = toast_message[:299].rstrip() + "…"
            self._show_toast("error", "Some files couldn't be converted", toast_message, 10000)

        # Keep batch metadata until the summary above has read it, then reset.
        self._batch_uids = []
        self._batch_total = 0
        self._apply_running_ui(False)
        self._refresh_history_views()

    # ==================================================================
    # History actions, folders and toasts
    # ==================================================================
    def _clear_history(self) -> None:
        try:
            total = self.store.count()
        except Exception:
            total = 0
        if total <= 0:
            return
        answer = QMessageBox.question(
            self,
            "Clear history",
            f"Delete all {pluralize(total, 'history record')}?\n\nConverted files on disk won't be touched.",
            QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No,
            QMessageBox.StandardButton.No,
        )
        if answer != QMessageBox.StandardButton.Yes:
            return
        try:
            self.store.clear()
        except Exception as exc:
            self._show_toast("error", "Couldn't clear history", str(exc), 7000)
            return
        self._refresh_history_views()
        self._show_toast("info", "History cleared", "Your conversion log has been removed from this device.")

    def _open_folder(self, path: str | Path) -> None:
        folder = Path(path)
        try:
            if not folder.exists() or not folder.is_dir():
                self._show_toast("error", "Folder not found", f"{folder} no longer exists on this device.")
                return
        except OSError as exc:
            self._show_toast("error", "Folder not found", str(exc))
            return
        if not QDesktopServices.openUrl(QUrl.fromLocalFile(str(folder))):
            self._show_toast(
                "error",
                "Couldn't open the folder",
                "No file manager seems to be available for this desktop session.",
            )

    def _open_item_folder(self, uid: int) -> None:
        item = self._item(uid)
        if item is not None and item.status == "done" and item.output_path is not None:
            self._open_folder(item.output_path.parent)

    def _show_toast(self, kind: str, title: str, message: str = "", timeout_ms: int = 5500) -> None:
        overlay = self.centralWidget()
        if overlay is None:
            return
        while len(self._toasts) >= 3:
            oldest = self._toasts[0]
            self._toasts.pop(0)
            oldest.hide()
            oldest.deleteLater()
        toast = Toast(overlay, kind, title, message, timeout_ms)
        toast.dismissed.connect(self._on_toast_dismissed)
        self._toasts.append(toast)
        toast.adjustSize()
        self._layout_toasts()
        toast.show()
        toast.raise_()

    def _on_toast_dismissed(self, toast: Toast) -> None:
        if toast in self._toasts:
            self._toasts.remove(toast)
        self._layout_toasts()

    def _layout_toasts(self) -> None:
        overlay = self.centralWidget()
        if overlay is None:
            return
        bottom = overlay.height() - 24
        for toast in reversed(self._toasts):
            if not toast.isVisible() and toast.height() <= 0:
                toast.adjustSize()
            height = max(52, toast.height() or toast.sizeHint().height())
            y = max(12, bottom - height)
            toast.setGeometry(overlay.width() - 448 - 28, y, 448, height)
            bottom = y - 10

    # ==================================================================
    # Window events
    # ==================================================================
    def resizeEvent(self, event) -> None:
        super().resizeEvent(event)
        self._layout_toasts()

    def closeEvent(self, event) -> None:
        if self._running:
            answer = QMessageBox.question(
                self,
                "Conversion in progress",
                "A conversion is still running. Quit and cancel it?",
                QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No,
                QMessageBox.StandardButton.No,
            )
            if answer != QMessageBox.StandardButton.Yes:
                event.ignore()
                return
            self._runner.cancel()
        super().closeEvent(event)
