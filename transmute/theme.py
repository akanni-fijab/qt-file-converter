"""Design tokens, palette, and the application-wide Qt Style Sheet."""
from __future__ import annotations

from pathlib import Path

ASSETS = Path(__file__).resolve().parent / "assets"

# -- Palette ---------------------------------------------------------------
BG = "#121212"
CARD = "#252526"
CARD_BORDER = "#303033"
INSET = "#1C1C1E"
INSET_ALT = "#18181A"
INSET_BORDER = "#353538"
TEXT = "#E0E0E0"
TEXT_STRONG = "#F5F5F5"
MUTED = "#9A9AA1"
FAINT = "#74747B"
ACCENT = "#2DD4BF"
ACCENT_HOVER = "#5EEAD4"
ACCENT_PRESSED = "#14B8A6"
ACCENT_INK = "#052E2B"
SUCCESS = "#34D399"
DANGER = "#F87171"
DANGER_SOFT = "#FCA5A5"
WARNING = "#FBBF24"
VIOLET = "#A78BFA"
BLUE = "#60A5FA"

CATEGORY_COLORS = {
    "image": ACCENT,
    "audio": WARNING,
    "video": VIOLET,
    "document": BLUE,
}

CATEGORY_ICONS = {
    "image": "image",
    "audio": "music",
    "video": "film",
    "document": "file-text",
}


def load_stylesheet() -> str:
    assets = ASSETS.as_posix()
    return _QSS.replace("__ASSETS__", assets)


_QSS = r"""
/* ======================================================================
   Base
   ====================================================================== */
* {
    outline: none;
}
QWidget {
    background: transparent;
    color: #E0E0E0;
    font-family: "Inter";
    font-size: 13px;
}
QMainWindow, QDialog {
    background-color: #121212;
}
QLabel {
    background: transparent;
    border: none;
}
QToolTip {
    background-color: #2D2D30;
    color: #F0F0F2;
    border: 1px solid #45454B;
    border-radius: 6px;
    padding: 6px 8px;
    font-size: 12px;
}

/* ======================================================================
   Header / navigation
   ====================================================================== */
QFrame#header {
    background-color: #121212;
    border: none;
    border-bottom: 1px solid #202023;
}
QFrame#logoMark {
    background: qlineargradient(x1:0, y1:0, x2:1, y2:1, stop:0 #5EEAD4, stop:0.5 #2DD4BF, stop:1 #0D9488);
    border: none;
    border-radius: 11px;
}
QLabel#brandName {
    font-family: "Plus Jakarta Sans";
    font-size: 21px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#brandTag {
    color: #84848B;
    font-size: 9px;
    font-weight: 700;
}
QPushButton[nav="true"] {
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 10px;
    padding: 8px 14px;
    color: #9A9AA1;
    font-weight: 600;
    font-size: 13px;
}
QPushButton[nav="true"]:hover {
    color: #F0F0F2;
    background-color: #1D1D1F;
}
QPushButton[nav="true"]:checked {
    color: #F5F5F5;
    background-color: #252526;
    border: 1px solid #3A3A3F;
}
QFrame#enginePill {
    background-color: #1B1B1D;
    border: 1px solid #2C2C2F;
    border-radius: 14px;
}
QFrame#enginePill[available="false"] {
    background-color: #201C16;
    border-color: #4B3D28;
}
QLabel#engineName {
    color: #BCBCC2;
    font-size: 11px;
    font-weight: 600;
}
QFrame#enginePill[available="false"] QLabel#engineName {
    color: #B8A27F;
}
QLabel#engineDot {
    background-color: #34D399;
    border-radius: 3px;
}
QLabel#engineDot[available="false"] {
    background-color: #F59E0B;
}
QLabel#enginesLabel {
    color: #696970;
    font-size: 9px;
    font-weight: 700;
}

/* ======================================================================
   Cards, wells and typography
   ====================================================================== */
QFrame[card="true"] {
    background-color: #252526;
    border: 1px solid #303033;
    border-radius: 18px;
}
QFrame[well="true"] {
    background-color: #1C1C1E;
    border: 1px solid #353538;
    border-radius: 12px;
}
QFrame#cardIconTile {
    background-color: #303034;
    border: 1px solid #3B3B40;
    border-radius: 11px;
}
QLabel#pageTitle {
    font-family: "Plus Jakarta Sans";
    font-size: 29px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#pageSubtitle {
    color: #94949B;
    font-size: 13px;
}
QLabel#sectionTitle {
    font-family: "Plus Jakarta Sans";
    font-size: 16px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#queueTitle {
    font-family: "Plus Jakarta Sans";
    font-size: 17px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#overline {
    color: #85858C;
    font-size: 9px;
    font-weight: 700;
}
QLabel#helperText {
    color: #8D8D94;
    font-size: 11px;
}
QLabel#destPath {
    font-family: "JetBrains Mono";
    font-size: 11px;
    color: #D9D9DD;
}
QLabel#destPath[placeholder="true"] {
    font-family: "Inter";
    font-size: 12px;
    color: #8F8F96;
}
QLabel#footnote {
    color: #7E7E85;
    font-size: 11px;
}

/* ======================================================================
   Buttons
   ====================================================================== */
QPushButton {
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 10px;
    padding: 8px 14px;
    color: #E0E0E0;
    font-weight: 600;
    font-size: 13px;
}
QPushButton[variant="primary"] {
    background-color: #2DD4BF;
    border: 1px solid #2DD4BF;
    color: #052E2B;
    padding: 10px 18px;
}
QPushButton[variant="primary"]:hover {
    background-color: #5EEAD4;
    border-color: #5EEAD4;
    color: #04211F;
}
QPushButton[variant="primary"]:pressed {
    background-color: #14B8A6;
    border-color: #14B8A6;
}
QPushButton[variant="primary"]:disabled {
    background-color: #1C3835;
    border-color: #1C3835;
    color: #5D8B85;
}
QPushButton[variant="secondary"] {
    background-color: #2E2E32;
    border: 1px solid #3C3C41;
    color: #E8E8EB;
}
QPushButton[variant="secondary"]:hover {
    background-color: #38383D;
    border-color: #4D4D54;
    color: #FFFFFF;
}
QPushButton[variant="secondary"]:pressed {
    background-color: #28282B;
}
QPushButton[variant="secondary"]:disabled {
    background-color: #262629;
    border-color: #2E2E32;
    color: #67676E;
}
QPushButton[variant="ghost"] {
    background-color: transparent;
    border: 1px solid transparent;
    color: #B6B6BD;
    padding: 7px 10px;
    border-radius: 9px;
}
QPushButton[variant="ghost"]:hover {
    background-color: #303034;
    color: #FFFFFF;
}
QPushButton[variant="ghost"]:pressed {
    background-color: #28282B;
}
QPushButton[variant="ghost"]:disabled {
    background-color: transparent;
    color: #5F5F66;
}
QPushButton[variant="danger"] {
    background-color: #2B1719;
    border: 1px solid #5C2B31;
    color: #FCA5A5;
    padding: 10px 18px;
}
QPushButton[variant="danger"]:hover {
    background-color: #3A1D20;
    border-color: #7A363E;
    color: #FECACA;
}
QPushButton[variant="danger"]:pressed {
    background-color: #241315;
}
QPushButton[variant="ghostDanger"] {
    background-color: transparent;
    border: 1px solid transparent;
    color: #DA989E;
    padding: 7px 10px;
    border-radius: 9px;
}
QPushButton[variant="ghostDanger"]:hover {
    background-color: #35201F;
    color: #FECACA;
}
QPushButton[variant="ghostDanger"]:disabled {
    background-color: transparent;
    color: #5D5355;
}
QPushButton[variant="icon"] {
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 9px;
    padding: 7px;
}
QPushButton[variant="icon"]:hover {
    background-color: #36363A;
    border-color: #47474D;
}
QPushButton[variant="icon"]:pressed {
    background-color: #2B2B2E;
}
QPushButton[variant="icon"]:disabled {
    background-color: transparent;
    border-color: transparent;
}
QPushButton[size="large"] {
    border-radius: 12px;
}
QPushButton[variant="primary"][size="large"] {
    padding: 12px 18px;
    font-size: 14px;
}
QPushButton[variant="danger"][size="large"] {
    padding: 12px 18px;
    font-size: 14px;
}
QPushButton[compact="true"] {
    padding: 5px 10px;
    font-size: 12px;
    border-radius: 8px;
}

/* ======================================================================
   Drop zone
   ====================================================================== */
QFrame#dropZone {
    background-color: #18181A;
    border: 2px dashed #3C3C42;
    border-radius: 18px;
}
QFrame#dropZone:hover {
    background-color: #1A1A1D;
    border-color: #505058;
}
QFrame#dropZone[dragActive="true"] {
    background-color: #142623;
    border-color: #2DD4BF;
}
QFrame#dropIconTile {
    background-color: rgba(45, 212, 191, 0.10);
    border: 1px solid rgba(45, 212, 191, 0.22);
    border-radius: 18px;
}
QFrame#dropIconTileSmall {
    background-color: rgba(45, 212, 191, 0.10);
    border: 1px solid rgba(45, 212, 191, 0.20);
    border-radius: 12px;
}
QLabel#dropTitle {
    font-family: "Plus Jakarta Sans";
    font-size: 22px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#dropTitleCompact {
    font-family: "Plus Jakarta Sans";
    font-size: 15px;
    font-weight: 700;
    color: #F0F0F2;
}
QLabel#dropSubtitle {
    color: #96969D;
    font-size: 13px;
}
QLabel#dropSubtitleCompact {
    color: #8D8D94;
    font-size: 12px;
}
QFrame[chip="format"] {
    background-color: #1F1F22;
    border: 1px solid #313135;
    border-radius: 15px;
}
QFrame[chip="format"] QLabel {
    color: #B4B4BB;
    font-size: 11px;
    font-weight: 600;
}
QFrame[chip="format"] QLabel#chipTitle {
    color: #DCDCE1;
    font-weight: 700;
}
QFrame[chip="format"] QLabel#chipFormats {
    color: #85858C;
    font-weight: 500;
}

/* ======================================================================
   Queue rows
   ====================================================================== */
QLabel[chip="count"] {
    background-color: #353539;
    color: #CFCFD4;
    border-radius: 10px;
    padding: 0px 9px;
    font-size: 10px;
    font-weight: 700;
}
QLabel[chip="source"] {
    background-color: #263B38;
    color: #7DE3D5;
    border-radius: 10px;
    padding: 0px 8px;
    font-size: 9px;
    font-weight: 700;
}
QLabel[chip="custom"] {
    background-color: #3C3524;
    color: #FCD34D;
    border-radius: 10px;
    padding: 0px 8px;
    font-size: 9px;
    font-weight: 700;
}
QLabel[chip="ready"] {
    background-color: #333337;
    color: #ADADB4;
    border-radius: 10px;
    padding: 0px 8px;
    font-size: 9px;
    font-weight: 700;
}
QLabel[chip="converting"] {
    background-color: rgba(45, 212, 191, 0.16);
    color: #5EEAD4;
    border-radius: 10px;
    padding: 0px 8px;
    font-size: 9px;
    font-weight: 700;
}
QLabel[chip="done"] {
    background-color: rgba(52, 211, 153, 0.14);
    color: #6EE7B7;
    border-radius: 10px;
    padding: 0px 8px;
    font-size: 9px;
    font-weight: 700;
}
QLabel[chip="failed"] {
    background-color: rgba(248, 113, 113, 0.16);
    color: #FCA5A5;
    border-radius: 10px;
    padding: 0px 8px;
    font-size: 9px;
    font-weight: 700;
}
QFrame#fileRow {
    background-color: #1D1D1F;
    border: 1px solid #333337;
    border-radius: 13px;
}
QFrame#fileRow[state="converting"] {
    background-color: #1B2826;
    border-color: #2DD4BF;
}
QFrame#fileRow[state="done"] {
    background-color: #1C2522;
    border-color: #2D4B42;
}
QFrame#fileRow[state="failed"] {
    background-color: #271C1E;
    border-color: #64373D;
}
QLabel#catTile {
    border-radius: 11px;
}
QLabel#catTile[category="image"] {
    background-color: rgba(45, 212, 191, 0.12);
}
QLabel#catTile[category="audio"] {
    background-color: rgba(251, 191, 36, 0.12);
}
QLabel#catTile[category="video"] {
    background-color: rgba(167, 139, 250, 0.14);
}
QLabel#catTile[category="document"] {
    background-color: rgba(96, 165, 250, 0.13);
}
QLabel#rowName {
    color: #F0F0F2;
    font-size: 13px;
    font-weight: 600;
}
QLabel#rowMeta {
    color: #929299;
    font-size: 11px;
}
QLabel#rowError {
    color: #FCA5A5;
    font-size: 11px;
}

/* ======================================================================
   Inputs: combo box, menus, scroll bars
   ====================================================================== */
QComboBox {
    background-color: #1B1B1D;
    border: 1px solid #38383D;
    border-radius: 9px;
    padding: 7px 28px 7px 11px;
    color: #EFEFF1;
    font-weight: 600;
    font-size: 12px;
    min-height: 18px;
}
QComboBox:hover {
    background-color: #202023;
    border-color: #4D4D54;
}
QComboBox:focus, QComboBox:on {
    border-color: #2DD4BF;
}
QComboBox:disabled {
    background-color: #222225;
    border-color: #2D2D31;
    color: #73737A;
}
QComboBox::drop-down {
    subcontrol-origin: padding;
    subcontrol-position: top right;
    width: 28px;
    border: none;
    background: transparent;
}
QComboBox::down-arrow {
    image: url(__ASSETS__/icons/chevron-down.svg);
    width: 12px;
    height: 12px;
}
QComboBox QAbstractItemView {
    background-color: #252526;
    border: 1px solid #3F3F45;
    border-radius: 10px;
    padding: 6px;
    color: #E0E0E0;
    outline: 0;
    selection-background-color: #2B4744;
    selection-color: #FFFFFF;
}
QComboBox QAbstractItemView::item {
    min-height: 30px;
    padding: 3px 10px;
    border-radius: 6px;
}
QMenu {
    background-color: #252526;
    border: 1px solid #3F3F45;
    border-radius: 10px;
    padding: 6px;
    color: #E0E0E0;
}
QMenu::item {
    padding: 7px 28px 7px 12px;
    border-radius: 6px;
    background-color: transparent;
}
QMenu::item:selected {
    background-color: #343B3B;
    color: #FFFFFF;
}
QMenu::item:disabled {
    color: #7E7E85;
}
QMenu::separator {
    height: 1px;
    background-color: #3A3A3F;
    margin: 5px 8px;
}
QMenu::indicator {
    width: 14px;
    height: 14px;
}
QScrollArea {
    background: transparent;
    border: none;
}
QScrollArea > QWidget > QWidget {
    background: transparent;
}
QScrollBar:vertical {
    background: transparent;
    width: 8px;
    margin: 2px 0px 2px 0px;
}
QScrollBar::handle:vertical {
    background-color: #4A4A50;
    border-radius: 4px;
    min-height: 32px;
}
QScrollBar::handle:vertical:hover {
    background-color: #67676E;
}
QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical {
    height: 0px;
    background: transparent;
}
QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical {
    background: transparent;
}
QScrollBar:horizontal {
    background: transparent;
    height: 8px;
}
QScrollBar::handle:horizontal {
    background-color: #4A4A50;
    border-radius: 4px;
    min-width: 32px;
}
QScrollBar::add-line:horizontal, QScrollBar::sub-line:horizontal {
    width: 0px;
    background: transparent;
}

/* ======================================================================
   Progress + conversion card
   ====================================================================== */
QProgressBar {
    background-color: #19191B;
    border: 1px solid #343438;
    border-radius: 6px;
    min-height: 10px;
    max-height: 10px;
    text-align: center;
    color: transparent;
}
QProgressBar::chunk {
    border-radius: 5px;
    background: qlineargradient(x1:0, y1:0, x2:1, y2:0, stop:0 #14B8A6, stop:1 #5EEAD4);
}
QProgressBar[state="done"]::chunk {
    background: #34D399;
}
QProgressBar[state="error"]::chunk {
    background: #F87171;
}
QLabel#summaryTitle {
    font-family: "Plus Jakarta Sans";
    font-size: 15px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#summaryMeta {
    color: #96969D;
    font-size: 12px;
}
QLabel#progressPercent {
    font-family: "Plus Jakarta Sans";
    font-size: 23px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#progressStatus {
    color: #B4B4BB;
    font-size: 12px;
}
QLabel#progressDetail {
    font-family: "JetBrains Mono";
    font-size: 11px;
    color: #85858C;
}
QFrame#errorBanner {
    background-color: rgba(248, 113, 113, 0.08);
    border: 1px solid rgba(248, 113, 113, 0.28);
    border-radius: 10px;
}
QLabel#errorTitle {
    color: #FCA5A5;
    font-size: 12px;
    font-weight: 700;
}
QLabel#errorDetail {
    color: #D6A3A3;
    font-size: 11px;
}

/* ======================================================================
   History page
   ====================================================================== */
QLabel#statLabel {
    color: #929299;
    font-size: 11px;
    font-weight: 600;
}
QLabel#statValue {
    font-family: "Plus Jakarta Sans";
    font-size: 28px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#statValue[tone="success"] {
    color: #6EE7B7;
}
QLabel#statValue[tone="failed"] {
    color: #FCA5A5;
}
QLabel#statIconTile {
    border-radius: 12px;
}
QLabel#statIconTile[tone="neutral"] {
    background-color: rgba(45, 212, 191, 0.11);
}
QLabel#statIconTile[tone="success"] {
    background-color: rgba(52, 211, 153, 0.12);
}
QLabel#statIconTile[tone="failed"] {
    background-color: rgba(248, 113, 113, 0.12);
}
QLabel#tableTitle {
    font-family: "Plus Jakarta Sans";
    font-size: 16px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#tableCount {
    color: #85858C;
    font-size: 12px;
}
QTableWidget {
    background-color: transparent;
    alternate-background-color: transparent;
    border: none;
    gridline-color: transparent;
    color: #E0E0E0;
    outline: 0;
    font-size: 12px;
    selection-background-color: #2D2D30;
    selection-color: #F5F5F5;
}
QTableWidget::item {
    border: none;
    border-bottom: 1px solid #303033;
    padding: 0px;
}
QTableWidget::item:selected {
    background-color: #2D2D30;
}
QHeaderView {
    background-color: transparent;
}
QHeaderView::section {
    background-color: transparent;
    color: #85858C;
    border: none;
    border-bottom: 1px solid #38383C;
    padding: 8px 10px;
    font-size: 10px;
    font-weight: 700;
}
QTableCornerButton::section {
    background-color: transparent;
    border: none;
}
QLabel#cellName {
    color: #ECECEF;
    font-size: 12px;
    font-weight: 600;
}
QLabel#cellSub {
    color: #83838A;
    font-size: 10px;
}
QLabel#cellText {
    color: #B9B9BF;
    font-size: 12px;
}
QLabel#cellTarget {
    color: #5EEAD4;
    font-size: 12px;
    font-weight: 700;
}
QLabel#cellArrow {
    color: #6C6C73;
    font-size: 12px;
    font-weight: 700;
}
QLabel#cellMuted {
    color: #85858C;
    font-size: 11px;
    font-family: "JetBrains Mono";
}
QLabel#emptyTitle {
    font-family: "Plus Jakarta Sans";
    font-size: 19px;
    font-weight: 700;
    color: #F5F5F5;
}
QLabel#emptyText {
    color: #909097;
    font-size: 13px;
}
QFrame#emptyIconTile {
    background-color: rgba(45, 212, 191, 0.10);
    border: 1px solid rgba(45, 212, 191, 0.22);
    border-radius: 22px;
}

/* ======================================================================
   Toasts + message boxes
   ====================================================================== */
QFrame#toast {
    background-color: #2B2B2E;
    border: 1px solid #424247;
    border-radius: 13px;
}
QFrame#toast[kind="success"] {
    border-color: #2F5A4F;
}
QFrame#toast[kind="error"] {
    border-color: #6B353C;
}
QFrame#toast[kind="info"] {
    border-color: #3D4A57;
}
QLabel#toastTitle {
    color: #F5F5F5;
    font-size: 13px;
    font-weight: 700;
}
QLabel#toastMessage {
    color: #B2B2B9;
    font-size: 12px;
}
QMessageBox {
    background-color: #1E1E20;
}
QMessageBox QLabel {
    color: #E0E0E0;
    font-size: 13px;
}
QMessageBox QPushButton {
    background-color: #2E2E32;
    border: 1px solid #3C3C41;
    border-radius: 9px;
    padding: 8px 18px;
    min-width: 78px;
    color: #E8E8EB;
    font-weight: 600;
}
QMessageBox QPushButton:hover {
    background-color: #38383D;
    border-color: #4D4D54;
}
QMessageBox QPushButton:default {
    background-color: #2DD4BF;
    border-color: #2DD4BF;
    color: #052E2B;
}
QMessageBox QPushButton:default:hover {
    background-color: #5EEAD4;
}
"""
