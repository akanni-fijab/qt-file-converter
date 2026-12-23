"""Reusable widgets for Transmute's interface."""
from __future__ import annotations

from pathlib import Path

from PyQt6.QtCore import QEvent, QPoint, QSize, Qt, QTimer, pyqtSignal
from PyQt6.QtGui import QColor, QFont
from PyQt6.QtWidgets import (
    QAbstractItemView,
    QComboBox,
    QFrame,
    QGraphicsDropShadowEffect,
    QGridLayout,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QStackedWidget,
    QTableWidget,
    QVBoxLayout,
    QWidget,
)

from . import formats as fmt
from . import icons, theme
from .history import HistoryEntry, HistoryStore


# ---------------------------------------------------------------------------
# Small helpers
# ---------------------------------------------------------------------------

def human_size(num_bytes: int | float) -> str:
    size = float(max(0, num_bytes or 0))
    units = ["B", "KB", "MB", "GB", "TB"]
    index = 0
    while size >= 1024 and index < len(units) - 1:
        size /= 1024.0
        index += 1
    if index == 0:
        return f"{int(size)} B"
    if size >= 100:
        return f"{size:.0f} {units[index]}"
    return f"{size:.1f} {units[index]}"


def pluralize(count: int, singular: str, plural: str | None = None) -> str:
    word = singular if count == 1 else (plural or singular + "s")
    return f"{count} {word}"


def repolish(widget: QWidget) -> None:
    style = widget.style()
    if style is not None:
        style.unpolish(widget)
        style.polish(widget)
    widget.update()


def set_prop(widget: QWidget, name: str, value: object) -> None:
    if widget.property(name) == value:
        return
    widget.setProperty(name, value)
    repolish(widget)


def clear_layout(layout) -> None:
    """Remove and schedule deletion of every item in a layout."""
    while layout.count():
        item = layout.takeAt(0)
        widget = item.widget()
        if widget is not None:
            widget.setParent(None)
            widget.deleteLater()
        else:
            child = item.layout()
            if child is not None:
                clear_layout(child)


def make_button(
    text: str,
    icon_name: str | None = None,
    variant: str = "secondary",
    *,
    icon_color: str | None = None,
    icon_size: int = 16,
    size: str | None = None,
    compact: bool = False,
    tooltip: str | None = None,
) -> QPushButton:
    button = QPushButton(text)
    button.setProperty("variant", variant)
    button.setCursor(Qt.CursorShape.PointingHandCursor)
    if size:
        button.setProperty("size", size)
    if compact:
        button.setProperty("compact", True)
    if tooltip:
        button.setToolTip(tooltip)
    if icon_name:
        if icon_color is None:
            icon_color = {
                "primary": theme.ACCENT_INK,
                "danger": theme.DANGER_SOFT,
                "ghostDanger": "#DA989E",
            }.get(variant, theme.TEXT)
        button.setIcon(icons.icon(icon_name, icon_color, icon_size))
        button.setIconSize(QSize(icon_size, icon_size))
    return button


def make_icon_button(
    icon_name: str,
    tooltip: str,
    *,
    color: str = theme.MUTED,
    icon_size: int = 16,
    button_size: int = 32,
) -> QPushButton:
    button = QPushButton()
    button.setProperty("variant", "icon")
    button.setCursor(Qt.CursorShape.PointingHandCursor)
    button.setFixedSize(button_size, button_size)
    button.setIcon(icons.icon(icon_name, color, icon_size))
    button.setIconSize(QSize(icon_size, icon_size))
    button.setToolTip(tooltip)
    button.setAccessibleName(tooltip)
    return button


def set_icon_color(button: QPushButton, icon_name: str, color: str, icon_size: int = 16) -> None:
    button.setIcon(icons.icon(icon_name, color, icon_size))
    button.setIconSize(QSize(icon_size, icon_size))


def make_chip(text: str, kind: str, *, min_width: int = 0, height: int = 22) -> QLabel:
    chip = QLabel(text)
    chip.setProperty("chip", kind)
    chip.setAlignment(Qt.AlignmentFlag.AlignCenter)
    chip.setFixedHeight(height)
    if min_width:
        chip.setMinimumWidth(min_width)
    return chip


def set_chip(chip: QLabel, text: str, kind: str) -> None:
    chip.setText(text)
    set_prop(chip, "chip", kind)


def apply_tracking(label: QLabel, spacing: float) -> None:
    font = label.font()
    font.setLetterSpacing(QFont.SpacingType.AbsoluteSpacing, spacing)
    label.setFont(font)


# ---------------------------------------------------------------------------
# Elided label
# ---------------------------------------------------------------------------

class ElidedLabel(QLabel):
    """A single-line label that elides its full text to fit its width."""

    def __init__(
        self,
        text: str = "",
        mode: Qt.TextElideMode = Qt.TextElideMode.ElideRight,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self._full_text = ""
        self._mode = mode
        self.setTextFormat(Qt.TextFormat.PlainText)
        self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Preferred)
        self.setMinimumWidth(0)
        self.set_full_text(text)

    def set_full_text(self, text: str) -> None:
        self._full_text = text or ""
        self._apply()
        self.setToolTip(self._full_text)

    def full_text(self) -> str:
        return self._full_text

    def setText(self, text: str) -> None:  # keep QLabel API intuitive
        self.set_full_text(text)

    def _apply(self) -> None:
        metrics = self.fontMetrics()
        available = max(0, self.width() - 2)
        if available <= 0:
            elided = self._full_text
        else:
            elided = metrics.elidedText(self._full_text, self._mode, available)
        QLabel.setText(self, elided)

    def resizeEvent(self, event) -> None:
        super().resizeEvent(event)
        self._apply()

    def changeEvent(self, event) -> None:
        super().changeEvent(event)
        if event.type() in (QEvent.Type.FontChange, QEvent.Type.StyleChange):
            self._apply()


# ---------------------------------------------------------------------------
# Format combo box
# ---------------------------------------------------------------------------

class FormatComboBox(QComboBox):
    """A styled combo box tuned for format selection (no accidental wheel changes)."""

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setMaxVisibleItems(14)
        self.setFocusPolicy(Qt.FocusPolicy.StrongFocus)
        self.view().setTextElideMode(Qt.TextElideMode.ElideNone)
        self.view().setVerticalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAsNeeded)

    def wheelEvent(self, event) -> None:
        event.ignore()

    def showPopup(self) -> None:
        metrics = self.fontMetrics()
        widest = max((metrics.horizontalAdvance(self.itemText(i)) for i in range(self.count())), default=0)
        self.view().setMinimumWidth(max(self.width(), widest + 48))
        super().showPopup()


# ---------------------------------------------------------------------------
# Drop zone
# ---------------------------------------------------------------------------

class DropZone(QFrame):
    filesDropped = pyqtSignal(list)
    browseRequested = pyqtSignal()

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setObjectName("dropZone")
        self.setAcceptDrops(True)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Expanding)
        self.setMinimumHeight(300)
        self._compact: bool | None = None
        self._drag_active = False
        self._locked = False
        self._browse_button: QPushButton | None = None
        self._root = QVBoxLayout(self)
        self._root.setSpacing(0)
        self.set_compact(False)

    # -- contents ----------------------------------------------------------
    def _chip(self, icon_name: str, color: str, title: str, formats_text: str) -> QFrame:
        chip = QFrame()
        chip.setProperty("chip", "format")
        chip.setFixedHeight(32)
        chip.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Fixed)
        chip.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
        layout = QHBoxLayout(chip)
        layout.setContentsMargins(12, 0, 12, 0)
        layout.setSpacing(6)
        icon_label = QLabel()
        icon_label.setPixmap(icons.pixmap(icon_name, color, 15))
        icon_label.setFixedSize(16, 16)
        icon_label.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
        title_label = QLabel(title)
        title_label.setObjectName("chipTitle")
        title_label.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
        formats_label = QLabel(formats_text)
        formats_label.setObjectName("chipFormats")
        formats_label.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
        layout.addWidget(icon_label)
        layout.addWidget(title_label)
        layout.addWidget(formats_label)
        layout.addStretch(1)
        return chip

    def _build(self) -> None:
        clear_layout(self._root)
        if self._compact:
            self._root.setContentsMargins(18, 12, 18, 12)
            row = QHBoxLayout()
            row.setSpacing(12)
            icon_tile = QFrame()
            icon_tile.setObjectName("dropIconTileSmall")
            icon_tile.setFixedSize(46, 46)
            icon_tile.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
            tile_layout = QVBoxLayout(icon_tile)
            tile_layout.setContentsMargins(0, 0, 0, 0)
            tile_layout.addWidget(self._icon_label("upload", theme.ACCENT, 21), 0, Qt.AlignmentFlag.AlignCenter)
            row.addWidget(icon_tile)

            text_col = QVBoxLayout()
            text_col.setSpacing(1)
            title = QLabel("Add more files")
            title.setObjectName("dropTitleCompact")
            title.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
            subtitle = QLabel("Drop them here, or browse from your computer")
            subtitle.setObjectName("dropSubtitleCompact")
            subtitle.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
            text_col.addWidget(title)
            text_col.addWidget(subtitle)
            row.addLayout(text_col)
            row.addStretch(1)

            self._browse_button = make_button("Add files", "folder-open", "secondary", icon_size=15)
            self._browse_button.setEnabled(not self._locked)
            self._browse_button.clicked.connect(self.browseRequested.emit)
            row.addWidget(self._browse_button)
            self._root.addLayout(row)
            return

        self._root.setContentsMargins(28, 28, 28, 28)
        self._root.addStretch(1)

        icon_tile = QFrame()
        icon_tile.setObjectName("dropIconTile")
        icon_tile.setFixedSize(68, 68)
        icon_tile.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
        tile_layout = QVBoxLayout(icon_tile)
        tile_layout.setContentsMargins(0, 0, 0, 0)
        tile_layout.addWidget(self._icon_label("upload", theme.ACCENT, 30), 0, Qt.AlignmentFlag.AlignCenter)
        self._root.addWidget(icon_tile, 0, Qt.AlignmentFlag.AlignHCenter)
        self._root.addSpacing(16)

        title = QLabel("Drop files to convert")
        title.setObjectName("dropTitle")
        title.setAlignment(Qt.AlignmentFlag.AlignCenter)
        title.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
        self._root.addWidget(title)
        self._root.addSpacing(6)

        subtitle = QLabel("Images, audio, video and documents — all in one clean workspace.")
        subtitle.setObjectName("dropSubtitle")
        subtitle.setAlignment(Qt.AlignmentFlag.AlignCenter)
        subtitle.setWordWrap(True)
        subtitle.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
        self._root.addWidget(subtitle)
        self._root.addSpacing(18)

        self._browse_button = make_button("Browse files", "folder-open", "primary", icon_size=16)
        self._browse_button.setMinimumHeight(42)
        self._browse_button.setMinimumWidth(164)
        self._browse_button.setEnabled(not self._locked)
        self._browse_button.clicked.connect(self.browseRequested.emit)
        self._root.addWidget(self._browse_button, 0, Qt.AlignmentFlag.AlignHCenter)
        self._root.addSpacing(22)

        grid = QGridLayout()
        grid.setHorizontalSpacing(8)
        grid.setVerticalSpacing(8)
        chips = [
            ("image", theme.ACCENT, "Images", "JPG · PNG · WebP · +6"),
            ("music", theme.WARNING, "Audio", "MP3 · WAV · FLAC · +6"),
            ("film", theme.VIOLET, "Video", "MP4 · MKV · MOV · +6"),
            ("file-text", theme.BLUE, "Documents", "PDF · DOCX · MD · +6"),
        ]
        for index, (icon_name, color, label, formats_text) in enumerate(chips):
            grid.addWidget(self._chip(icon_name, color, label, formats_text), index // 2, index % 2)
        grid.setColumnStretch(0, 1)
        grid.setColumnStretch(1, 1)
        self._root.addLayout(grid)
        self._root.addStretch(1)

    @staticmethod
    def _icon_label(icon_name: str, color: str, size: int) -> QLabel:
        label = QLabel()
        label.setPixmap(icons.pixmap(icon_name, color, size, 1.9))
        label.setFixedSize(size + 2, size + 2)
        label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        label.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents, True)
        return label

    def set_compact(self, compact: bool) -> None:
        if self._compact == compact:
            return
        self._compact = compact
        if compact:
            self.setFixedHeight(92)
            self.setMinimumHeight(92)
            self.setMaximumHeight(92)
        else:
            self.setMinimumHeight(300)
            self.setMaximumHeight(16777215)
            self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Expanding)
        self._build()

    def set_locked(self, locked: bool) -> None:
        """Lock browsing (conversion in progress). Drops still emit so the
        window can explain why files cannot be added right now."""
        self._locked = locked
        if self._browse_button is not None:
            self._browse_button.setEnabled(not locked)

    # -- drag & drop -------------------------------------------------------
    def _set_drag_active(self, active: bool) -> None:
        if self._drag_active == active:
            return
        self._drag_active = active
        set_prop(self, "dragActive", active)

    @staticmethod
    def _local_paths(mime) -> list[str]:
        if not mime.hasUrls():
            return []
        paths: list[str] = []
        for url in mime.urls():
            if url.isLocalFile():
                paths.append(url.toLocalFile())
        return paths

    def dragEnterEvent(self, event) -> None:
        if self._local_paths(event.mimeData()):
            event.acceptProposedAction()
            self._set_drag_active(True)
        else:
            event.ignore()

    def dragMoveEvent(self, event) -> None:
        if self._local_paths(event.mimeData()):
            event.acceptProposedAction()
        else:
            event.ignore()

    def dragLeaveEvent(self, event) -> None:
        self._set_drag_active(False)
        super().dragLeaveEvent(event)

    def dropEvent(self, event) -> None:
        self._set_drag_active(False)
        paths = self._local_paths(event.mimeData())
        if not paths:
            event.ignore()
            return
        event.acceptProposedAction()
        self.filesDropped.emit(paths)

    def mouseReleaseEvent(self, event) -> None:
        if event.button() == Qt.MouseButton.LeftButton and not self._locked:
            self.browseRequested.emit()
        super().mouseReleaseEvent(event)


# ---------------------------------------------------------------------------
# Queue row
# ---------------------------------------------------------------------------

class FileRow(QFrame):
    targetChanged = pyqtSignal(str)
    removeRequested = pyqtSignal()
    openFolderRequested = pyqtSignal()

    def __init__(
        self,
        path: Path,
        file_format: fmt.Format,
        size_bytes: int,
        targets: list[str],
        initial_target: str,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.path = path
        self.file_format = file_format
        self.targets = list(targets)
        self._state = "ready"
        self._action_mode = "remove"
        self._output_path: Path | None = None
        self._updating = False

        self.setObjectName("fileRow")
        self.setProperty("state", "ready")
        self.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Preferred)

        root = QHBoxLayout(self)
        root.setContentsMargins(12, 10, 10, 10)
        root.setSpacing(10)

        category = file_format.category
        cat_color = theme.CATEGORY_COLORS[category]
        self._tile = QLabel()
        self._tile.setObjectName("catTile")
        self._tile.setProperty("category", category)
        self._tile.setFixedSize(42, 42)
        self._tile.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._tile.setPixmap(icons.pixmap(theme.CATEGORY_ICONS[category], cat_color, 20))
        root.addWidget(self._tile)

        text_col = QVBoxLayout()
        text_col.setContentsMargins(0, 0, 0, 0)
        text_col.setSpacing(1)
        text_col.addStretch(1)
        self.name_label = ElidedLabel(path.name, Qt.TextElideMode.ElideRight)
        self.name_label.setObjectName("rowName")
        self.meta_label = ElidedLabel(
            f"{file_format.label} {fmt.category_label(category).lower()}  ·  {human_size(size_bytes)}",
            Qt.TextElideMode.ElideRight,
        )
        self.meta_label.setObjectName("rowMeta")
        self.meta_label.setToolTip(str(path))
        self.error_label = ElidedLabel("", Qt.TextElideMode.ElideRight)
        self.error_label.setObjectName("rowError")
        self.error_label.setVisible(False)
        text_col.addWidget(self.name_label)
        text_col.addWidget(self.meta_label)
        text_col.addWidget(self.error_label)
        text_col.addStretch(1)
        root.addLayout(text_col, 1)

        arrow = QLabel()
        arrow.setPixmap(icons.pixmap("arrow-right", "#6D6D74", 15))
        arrow.setFixedSize(16, 16)
        arrow.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(arrow)

        self.combo = FormatComboBox()
        self.combo.setFixedWidth(128)
        self.combo.setFixedHeight(34)
        for target in self.targets:
            self.combo.addItem(fmt.FORMATS[target].label, target)
        initial_index = self.combo.findData(initial_target)
        if initial_index >= 0:
            self.combo.setCurrentIndex(initial_index)
        self.combo.currentIndexChanged.connect(self._on_combo_changed)
        root.addWidget(self.combo)

        self.chip = make_chip("READY", "ready", min_width=66)
        apply_tracking(self.chip, 0.35)
        root.addWidget(self.chip)

        self.action_button = make_icon_button("x", "Remove from queue", color="#A9A9B0", button_size=32)
        self.action_button.clicked.connect(self._on_action)
        root.addWidget(self.action_button)

        self.set_state("ready")

    def _on_combo_changed(self, _index: int) -> None:
        if self._updating:
            return
        self.targetChanged.emit(str(self.combo.currentData()))

    def _on_action(self) -> None:
        if self._action_mode == "folder":
            self.openFolderRequested.emit()
        else:
            self.removeRequested.emit()

    def current_target(self) -> str:
        return str(self.combo.currentData())

    def _set_action(self, icon_name: str, color: str, tooltip: str, enabled: bool) -> None:
        self.action_button.setIcon(icons.icon(icon_name, color, 15))
        self.action_button.setIconSize(QSize(15, 15))
        self.action_button.setToolTip(tooltip)
        self.action_button.setAccessibleName(tooltip)
        self.action_button.setEnabled(enabled)

    def set_state(
        self,
        state: str,
        *,
        progress: float = 0.0,
        error: str = "",
        output_path: Path | None = None,
    ) -> None:
        self._state = state
        self._output_path = output_path
        set_prop(self, "state", state)

        if state == "converting":
            set_chip(self.chip, f"{int(max(0.0, min(1.0, progress)) * 100)}%", "converting")
            self.chip.setToolTip("Converting…")
        elif state == "done":
            set_chip(self.chip, "DONE", "done")
            self.chip.setToolTip(f"Saved to\n{output_path}" if output_path else "Converted")
        elif state == "failed":
            set_chip(self.chip, "FAILED", "failed")
            self.chip.setToolTip(error or "Conversion failed")
        else:
            set_chip(self.chip, "READY", "ready")
            self.chip.setToolTip("Ready to convert")

        self.combo.setEnabled(state in ("ready", "failed"))

        show_error = state == "failed" and bool(error)
        self.error_label.set_full_text(error if show_error else "")
        self.error_label.setVisible(show_error)
        self.meta_label.setVisible(not show_error)
        if state == "failed":
            self.setToolTip(error)
        elif state == "done" and output_path:
            self.setToolTip(f"Saved to {output_path}")
        else:
            self.setToolTip("")

        if state == "done":
            self._action_mode = "folder"
            folder = str(output_path.parent) if output_path else ""
            self._set_action("folder-open", theme.ACCENT, f"Open output folder\n{folder}", True)
        elif state == "converting":
            self._action_mode = "remove"
            self._set_action("x", "#5B5B62", "Converting…", False)
        else:
            self._action_mode = "remove"
            self._set_action("x", "#A9A9B0", "Remove from queue", True)

    def update_progress(self, fraction: float) -> None:
        if self._state != "converting":
            return
        pct = int(max(0.0, min(1.0, fraction)) * 100)
        self.chip.setText(f"{pct}%")
        self.chip.setToolTip(f"Converting… {pct}%")


# ---------------------------------------------------------------------------
# Toast notification
# ---------------------------------------------------------------------------

class Toast(QFrame):
    dismissed = pyqtSignal(object)

    def __init__(
        self,
        parent: QWidget,
        kind: str,
        title: str,
        message: str = "",
        timeout_ms: int = 5500,
    ) -> None:
        super().__init__(parent)
        self._closing = False
        self._timeout_ms = timeout_ms
        self.setObjectName("toast")
        self.setProperty("kind", kind)
        self.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        self.setFixedWidth(448)
        self.setSizePolicy(QSizePolicy.Policy.Fixed, QSizePolicy.Policy.Minimum)

        icon_name, color = {
            "success": ("check-circle", theme.SUCCESS),
            "error": ("alert-circle", theme.DANGER),
            "info": ("info", theme.ACCENT),
        }.get(kind, ("info", theme.ACCENT))

        root = QHBoxLayout(self)
        root.setContentsMargins(14, 12, 8, 12)
        root.setSpacing(10)

        icon_label = QLabel()
        icon_label.setPixmap(icons.pixmap(icon_name, color, 20, 2.0))
        icon_label.setFixedSize(22, 22)
        root.addWidget(icon_label, 0, Qt.AlignmentFlag.AlignTop)

        text_col = QVBoxLayout()
        text_col.setContentsMargins(0, 0, 0, 0)
        text_col.setSpacing(2)
        title_label = QLabel(title)
        title_label.setObjectName("toastTitle")
        title_label.setWordWrap(True)
        text_col.addWidget(title_label)
        if message:
            clean_message = " ".join(str(message).split())
            message_label = QLabel(clean_message)
            message_label.setObjectName("toastMessage")
            message_label.setWordWrap(True)
            message_label.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
            text_col.addWidget(message_label)
        root.addLayout(text_col, 1)

        close_button = make_icon_button("x", "Dismiss", color="#A5A5AC", icon_size=14, button_size=28)
        close_button.clicked.connect(self._dismiss)
        root.addWidget(close_button, 0, Qt.AlignmentFlag.AlignTop)

        shadow = QGraphicsDropShadowEffect(self)
        shadow.setBlurRadius(38)
        shadow.setColor(QColor(0, 0, 0, 165))
        shadow.setOffset(0, 10)
        self.setGraphicsEffect(shadow)

        self._timer = QTimer(self)
        self._timer.setSingleShot(True)
        self._timer.timeout.connect(self._dismiss)
        self._timer.start(timeout_ms)

    def enterEvent(self, event) -> None:
        self._timer.stop()
        super().enterEvent(event)

    def leaveEvent(self, event) -> None:
        if not self._closing:
            self._timer.start(2200)
        super().leaveEvent(event)

    def _dismiss(self) -> None:
        if self._closing:
            return
        self._closing = True
        self._timer.stop()
        self.dismissed.emit(self)
        self.hide()
        self.deleteLater()


# ---------------------------------------------------------------------------
# History page
# ---------------------------------------------------------------------------

class StatCard(QFrame):
    def __init__(self, title: str, icon_name: str, tone: str, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setProperty("card", True)
        self.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        self.setFixedHeight(98)
        self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Fixed)

        root = QHBoxLayout(self)
        root.setContentsMargins(18, 14, 18, 14)
        root.setSpacing(14)

        color = {"neutral": theme.ACCENT, "success": theme.SUCCESS, "failed": theme.DANGER}.get(tone, theme.ACCENT)
        tile = QLabel()
        tile.setObjectName("statIconTile")
        tile.setProperty("tone", tone)
        tile.setFixedSize(46, 46)
        tile.setAlignment(Qt.AlignmentFlag.AlignCenter)
        tile.setPixmap(icons.pixmap(icon_name, color, 21))
        root.addWidget(tile)

        text_col = QVBoxLayout()
        text_col.setContentsMargins(0, 0, 0, 0)
        text_col.setSpacing(0)
        self.value_label = QLabel("0")
        self.value_label.setObjectName("statValue")
        self.value_label.setProperty("tone", tone)
        self.title_label = QLabel(title)
        self.title_label.setObjectName("statLabel")
        text_col.addWidget(self.value_label)
        text_col.addWidget(self.title_label)
        root.addLayout(text_col)
        root.addStretch(1)

    def set_value(self, value: int) -> None:
        self.value_label.setText(f"{value:,}")


class HistoryPage(QWidget):
    openConverterRequested = pyqtSignal()
    clearRequested = pyqtSignal()
    folderRequested = pyqtSignal(str)

    def __init__(self, store: HistoryStore, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.store = store
        self._entries: list[HistoryEntry] = []

        root = QVBoxLayout(self)
        root.setContentsMargins(30, 24, 30, 26)
        root.setSpacing(16)

        header = QHBoxLayout()
        header.setSpacing(12)
        title_col = QVBoxLayout()
        title_col.setSpacing(3)
        title = QLabel("History")
        title.setObjectName("pageTitle")
        subtitle = QLabel("Every conversion is logged locally, so you can retrace your steps anytime.")
        subtitle.setObjectName("pageSubtitle")
        title_col.addWidget(title)
        title_col.addWidget(subtitle)
        header.addLayout(title_col)
        header.addStretch(1)
        self.clear_button = make_button("Clear history", "trash", "ghostDanger", icon_size=15)
        self.clear_button.clicked.connect(self.clearRequested.emit)
        header.addWidget(self.clear_button, 0, Qt.AlignmentFlag.AlignBottom)
        root.addLayout(header)

        stats_row = QHBoxLayout()
        stats_row.setSpacing(14)
        self.stat_total = StatCard("All conversions", "layers", "neutral")
        self.stat_success = StatCard("Completed", "check-circle", "success")
        self.stat_failed = StatCard("Failed", "alert-triangle", "failed")
        stats_row.addWidget(self.stat_total)
        stats_row.addWidget(self.stat_success)
        stats_row.addWidget(self.stat_failed)
        root.addLayout(stats_row)

        self.table_card = QFrame()
        self.table_card.setProperty("card", True)
        self.table_card.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        self.table_card.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Expanding)
        card_layout = QVBoxLayout(self.table_card)
        card_layout.setContentsMargins(16, 14, 16, 12)
        card_layout.setSpacing(8)

        table_header = QHBoxLayout()
        table_header.setContentsMargins(4, 0, 4, 2)
        table_header.setSpacing(10)
        table_title = QLabel("Recent activity")
        table_title.setObjectName("tableTitle")
        self.table_count = QLabel("No records yet")
        self.table_count.setObjectName("tableCount")
        table_header.addWidget(table_title)
        table_header.addWidget(self.table_count)
        table_header.addStretch(1)
        note = QLabel("Stored locally on this device")
        note.setObjectName("helperText")
        table_header.addWidget(note)
        card_layout.addLayout(table_header)

        self.stack = QStackedWidget()
        self.table = self._build_table()
        self.empty_state = self._build_empty_state()
        self.stack.addWidget(self.table)
        self.stack.addWidget(self.empty_state)
        card_layout.addWidget(self.stack, 1)
        root.addWidget(self.table_card, 1)

        self.reload()

    def _build_table(self) -> QTableWidget:
        table = QTableWidget(0, 6)
        table.setHorizontalHeaderLabels(["STATUS", "FILE", "CONVERSION", "WHEN", "DESTINATION", ""])
        table.verticalHeader().setVisible(False)
        table.verticalHeader().setDefaultSectionSize(60)
        table.horizontalHeader().setFixedHeight(38)
        table.horizontalHeader().setHighlightSections(False)
        table.setShowGrid(False)
        table.setAlternatingRowColors(False)
        table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        table.setSelectionMode(QAbstractItemView.SelectionMode.SingleSelection)
        table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        table.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        table.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        table.setVerticalScrollMode(QAbstractItemView.ScrollMode.ScrollPerPixel)
        table.setWordWrap(False)

        header = table.horizontalHeader()
        header.setSectionResizeMode(0, QHeaderView.ResizeMode.Fixed)
        header.resizeSection(0, 108)
        header.setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        header.setSectionResizeMode(2, QHeaderView.ResizeMode.Fixed)
        header.resizeSection(2, 160)
        header.setSectionResizeMode(3, QHeaderView.ResizeMode.Fixed)
        header.resizeSection(3, 158)
        header.setSectionResizeMode(4, QHeaderView.ResizeMode.Stretch)
        header.setSectionResizeMode(5, QHeaderView.ResizeMode.Fixed)
        header.resizeSection(5, 96)
        header.setDefaultAlignment(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter)
        return table

    def _build_empty_state(self) -> QWidget:
        page = QWidget()
        root = QVBoxLayout(page)
        root.setContentsMargins(24, 24, 24, 24)
        root.setSpacing(0)
        root.addStretch(1)

        tile = QFrame()
        tile.setObjectName("emptyIconTile")
        tile.setFixedSize(78, 78)
        tile_layout = QVBoxLayout(tile)
        tile_layout.setContentsMargins(0, 0, 0, 0)
        icon_label = QLabel()
        icon_label.setPixmap(icons.pixmap("history", theme.ACCENT, 32, 1.8))
        icon_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        tile_layout.addWidget(icon_label)
        root.addWidget(tile, 0, Qt.AlignmentFlag.AlignHCenter)
        root.addSpacing(18)

        title = QLabel("No conversions yet")
        title.setObjectName("emptyTitle")
        title.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(title)
        root.addSpacing(6)

        text = QLabel("Convert a file and it will show up here — with its timestamp,\ntarget format and status — even after you restart Transmute.")
        text.setObjectName("emptyText")
        text.setAlignment(Qt.AlignmentFlag.AlignCenter)
        root.addWidget(text)
        root.addSpacing(18)

        button = make_button("Convert a file", "zap", "primary", icon_size=15)
        button.clicked.connect(self.openConverterRequested.emit)
        root.addWidget(button, 0, Qt.AlignmentFlag.AlignHCenter)
        root.addStretch(1)
        return page

    # -- data --------------------------------------------------------------
    def reload(self) -> None:
        counts = self.store.counts()
        entries = self.store.list_entries(limit=500)
        self._entries = entries
        self.stat_total.set_value(counts["total"])
        self.stat_success.set_value(counts["success"])
        self.stat_failed.set_value(counts["failed"])
        self.clear_button.setEnabled(counts["total"] > 0)

        if counts["total"] > len(entries):
            self.table_count.setText(f"Showing latest {len(entries):,} of {counts['total']:,}")
        elif counts["total"]:
            self.table_count.setText(f"{pluralize(counts['total'], 'record')}")
        else:
            self.table_count.setText("No records yet")

        self.table.setUpdatesEnabled(False)
        try:
            # Dropping to zero rows destroys the old cell widgets as well.
            self.table.setRowCount(0)
            self.table.setRowCount(len(entries))
            for row, entry in enumerate(entries):
                for column, widget in enumerate(self._row_widgets(entry)):
                    self.table.setCellWidget(row, column, widget)
        finally:
            self.table.setUpdatesEnabled(True)

        self.stack.setCurrentIndex(0 if entries else 1)

    def _row_widgets(self, entry: HistoryEntry) -> list[QWidget]:
        widgets: list[QWidget] = []

        # Status -----------------------------------------------------------
        status_box = QWidget()
        status_layout = QHBoxLayout(status_box)
        status_layout.setContentsMargins(8, 0, 4, 0)
        status_layout.setSpacing(0)
        success = entry.status == "success"
        chip = make_chip("SUCCESS" if success else "FAILED", "done" if success else "failed", min_width=72)
        apply_tracking(chip, 0.35)
        if entry.error:
            chip.setToolTip(entry.error)
        status_layout.addWidget(chip)
        status_layout.addStretch(1)
        widgets.append(status_box)

        # File -------------------------------------------------------------
        file_box = QWidget()
        file_box.setToolTip(entry.source_path)
        file_layout = QVBoxLayout(file_box)
        file_layout.setContentsMargins(8, 0, 8, 0)
        file_layout.setSpacing(1)
        file_layout.addStretch(1)
        name = ElidedLabel(entry.source_name, Qt.TextElideMode.ElideRight)
        name.setObjectName("cellName")
        name.setToolTip(entry.source_path)
        if success:
            sub_text = f"{entry.source_format.upper()} source  ·  {human_size(entry.output_size)} output"
        else:
            sub_text = f"{entry.source_format.upper()} source  ·  not converted"
        sub = ElidedLabel(sub_text, Qt.TextElideMode.ElideRight)
        sub.setObjectName("cellSub")
        sub.setToolTip(sub_text)
        file_layout.addWidget(name)
        file_layout.addWidget(sub)
        file_layout.addStretch(1)
        widgets.append(file_box)

        # Conversion -------------------------------------------------------
        source_fmt = fmt.FORMATS.get(entry.source_format)
        target_fmt = fmt.FORMATS.get(entry.target_format)
        source_label = source_fmt.label if source_fmt else entry.source_format.upper()
        target_label = target_fmt.label if target_fmt else entry.target_format.upper()
        conversion_box = QWidget()
        conversion_box.setToolTip(f"{source_label}  →  {target_label}")
        conversion_layout = QHBoxLayout(conversion_box)
        conversion_layout.setContentsMargins(8, 0, 8, 0)
        conversion_layout.setSpacing(7)
        source_label_widget = QLabel(source_label)
        source_label_widget.setObjectName("cellText")
        arrow = QLabel("→")
        arrow.setObjectName("cellArrow")
        target_label_widget = QLabel(target_label)
        target_label_widget.setObjectName("cellTarget")
        conversion_layout.addWidget(source_label_widget)
        conversion_layout.addWidget(arrow)
        conversion_layout.addWidget(target_label_widget)
        conversion_layout.addStretch(1)
        widgets.append(conversion_box)

        # When -------------------------------------------------------------
        when_box = QWidget()
        when_layout = QVBoxLayout(when_box)
        when_layout.setContentsMargins(8, 0, 8, 0)
        when_layout.setSpacing(1)
        when_layout.addStretch(1)
        dt = entry.created_dt
        date_label = QLabel(dt.strftime("%d %b %Y") if dt else entry.created_at)
        date_label.setObjectName("cellText")
        time_label = QLabel(dt.strftime("%H:%M:%S") if dt else "")
        time_label.setObjectName("cellSub")
        when_layout.addWidget(date_label)
        when_layout.addWidget(time_label)
        when_layout.addStretch(1)
        when_box.setToolTip(entry.timestamp_label)
        widgets.append(when_box)

        # Destination ------------------------------------------------------
        folder = entry.output_folder
        dest_box = QWidget()
        dest_box.setToolTip(entry.output_path or str(folder))
        dest_layout = QHBoxLayout(dest_box)
        dest_layout.setContentsMargins(6, 0, 6, 0)
        dest_layout.setSpacing(6)
        folder_icon = QLabel()
        folder_icon.setPixmap(icons.pixmap("folder", theme.FAINT, 14))
        folder_icon.setFixedSize(16, 16)
        dest_layout.addWidget(folder_icon)
        path_label = ElidedLabel(str(folder) if entry.output_path else "—", Qt.TextElideMode.ElideMiddle)
        path_label.setObjectName("cellMuted")
        path_label.setToolTip(entry.output_path or "")
        dest_layout.addWidget(path_label, 1)
        widgets.append(dest_box)

        # Action -----------------------------------------------------------
        action_box = QWidget()
        action_layout = QHBoxLayout(action_box)
        action_layout.setContentsMargins(4, 0, 8, 0)
        action_layout.setSpacing(0)
        action_layout.addStretch(1)
        open_button = make_button("Open", "folder-open", "secondary", compact=True, icon_size=13)
        open_button.setToolTip(f"Open output folder\n{folder}")
        open_button.setEnabled(bool(entry.output_path) and folder.exists())
        if not folder.exists():
            open_button.setToolTip(f"Output folder no longer exists\n{folder}")
        open_button.clicked.connect(lambda _checked=False, p=str(folder): self.folderRequested.emit(p))
        action_layout.addWidget(open_button)
        widgets.append(action_box)

        return widgets

    def entry_count(self) -> int:
        return len(self._entries)
