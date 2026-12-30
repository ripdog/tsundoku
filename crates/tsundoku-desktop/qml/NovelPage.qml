import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami
import org.kde.kirigami.delegates as Delegates
import nz.tsundoku.app

Kirigami.ScrollablePage {
    id: page

    required property string novelKey
    property var detail: null
    readonly property var novel: detail ? detail.novel : null
    readonly property bool started: novel !== null && !!novel.read_ms
    /// The chapter being read: the one open in the reader, or the one to go on at.
    readonly property var current: {
        const reader = applicationWindow().reader
        if (reader && reader.novelKey === novelKey)
            return reader.number
        return started ? novel.resume_chapter : null
    }
    onCurrentChanged: Qt.callLater(showCurrentChapter)

    /// Clicks pick chapters instead of opening them.
    property bool selecting: false
    /// The chapters picked: true by chapter number.
    property var selected: ({})
    readonly property int selectedCount: Object.keys(selected).length
    /// The chapter picked last, where a range starts.
    property int anchor: 0
    /// The chapters jobs are working on: { status, detail } by chapter number.
    property var activity: ({})
    property string lastResponse: ""

    title: novel ? (novel.translated_title || novel.title || novelKey) : novelKey

    function showNames() {
        namesDialog.open()
    }

    /// Opens the menu of the `index`th chapter (for snapshots).
    function showChapterMenu(index) {
        chapterMenu.show(detail.chapters[index])
    }

    function reload() {
        const response = Backend.novel(novelKey)
        if (response === lastResponse)
            return
        const value = applicationWindow().unwrap(response)
        if (value === null) {
            // Deleted on another device, if it was here before.
            if (detail !== null)
                Qt.callLater(applicationWindow().leaveNovel, novelKey)
            return
        }
        lastResponse = response
        // A new model would put the list back at the top.
        const offset = list.contentY - list.originY
        const keepPlace = detail !== null
        detail = value
        if (keepPlace) {
            list.forceLayout()
            list.contentY = list.originY + offset
        }
    }

    /// Scrolls to the chapter being read, unless it is already in view.
    function showCurrentChapter() {
        if (current === null || detail === null || list.height <= 0)
            return
        const index = detail.chapters.findIndex(chapter => chapter.number === current)
        if (index < 0)
            return
        const item = list.itemAtIndex(index)
        if (item === null || item.y < list.contentY
                || item.y + item.height > list.contentY + list.height)
            list.positionViewAtIndex(index, ListView.Center)
    }

    function updateActivity() {
        const response = JSON.parse(Backend.chaptersInProgress(novelKey))
        if (!response.ok)
            return
        const finished = Object.keys(activity).some(number => !(number in response.value))
        activity = response.value
        // Show at once that a chapter is translated.
        if (finished)
            reload()
    }

    /// Picks chapter `number`, or leaves it out again.
    function toggleSelected(number) {
        const next = Object.assign({}, selected)
        if (number in next)
            delete next[number]
        else
            next[number] = true
        selected = next
        anchor = number
        selecting = true
    }

    /// Picks the chapters from the one picked last to `number` as well.
    function selectTo(number) {
        const from = anchor > 0 ? Math.min(anchor, number) : number
        const to = Math.max(anchor, number)
        const next = Object.assign({}, selected)
        for (const chapter of detail.chapters) {
            if (chapter.number >= from && chapter.number <= to)
                next[chapter.number] = true
        }
        selected = next
        anchor = number
        selecting = true
    }

    function selectAll() {
        const next = {}
        for (const chapter of detail.chapters)
            next[chapter.number] = true
        selected = next
    }

    function endSelecting() {
        selecting = false
        selected = {}
        anchor = 0
    }

    /// Marks chapters as read or unread.
    function mark(numbers, read) {
        if (applicationWindow().unwrap(Backend.markChapters(
                novelKey, JSON.stringify(numbers), read)) !== null)
            endSelecting()
    }

    /// Marks the chapters picked.
    function markSelected(read) {
        mark(Object.keys(selected).map(Number), read)
    }

    Shortcut {
        sequence: "Escape"
        enabled: page.selecting && page.isCurrentPage
        onActivated: page.endSelecting()
    }

    actions: [
        Kirigami.Action {
            text: page.started ? "Continue Reading" : "Start Reading"
            icon.name: "media-playback-start"
            enabled: page.detail !== null && page.detail.chapters.length > 0
            onTriggered: applicationWindow().openReader(page.novelKey, page.novel.resume_chapter)
        },
        Kirigami.Action {
            text: "Get New Chapters"
            icon.name: "download"
            enabled: page.novel !== null && !!page.novel.source_url
            tooltip: enabled ? "Download chapters not yet in the library"
                             : "Run a job from the novel's URL once to record where it comes from"
            onTriggered: applicationWindow().getNewChapters(page.novel.source_url)
        },
        Kirigami.Action {
            text: "Names"
            icon.name: "im-user"
            onTriggered: page.showNames()
        },
        Kirigami.Action {
            text: "Select Chapters"
            icon.name: "edit-select"
            enabled: page.detail !== null && page.detail.chapters.length > 0
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: page.selecting = true
        },
        Kirigami.Action {
            text: "Translate Again…"
            icon.name: "view-refresh"
            enabled: page.novel !== null && !!page.novel.source_url
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: applicationWindow().addJob(page.novel.source_url, true, 0, 0,
                                                    page.novel.scout_limit)
        },
        Kirigami.Action {
            text: "Open on " + (page.novel ? applicationWindow().siteName(page.novel.site) : "Site")
            icon.name: "internet-services"
            enabled: page.novel !== null && !!page.novel.source_url
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: Qt.openUrlExternally(page.novel.source_url)
        },
        Kirigami.Action {
            text: "Copy Link"
            icon.name: "edit-copy"
            enabled: page.novel !== null && !!page.novel.source_url
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: applicationWindow().copyText(page.novel.source_url, "Link")
        },
        Kirigami.Action {
            text: "Move to Trash"
            icon.name: "user-trash"
            enabled: page.novel !== null
            displayHint: Kirigami.DisplayHint.AlwaysHide
            onTriggered: applicationWindow().trashNovel(page.novel)
        }
    ]

    Component.onCompleted: {
        reload()
        updateActivity()
    }

    Timer {
        id: refresh
        interval: 2000
        onTriggered: page.reload()
    }

    Connections {
        target: Backend
        function onQueueChanged() {
            page.updateActivity()
            if (!refresh.running)
                refresh.start()
        }
        function onLibraryChanged() { page.reload() }
    }
    Connections {
        target: applicationWindow()
        function onChapterLeft(novelKey) {
            if (novelKey === page.novelKey)
                page.reload()
        }
    }

    NamesDialog {
        id: namesDialog
        novelKey: page.novelKey
    }

    /// A chapter's right-click (or press-and-hold) menu.
    Controls.Menu {
        id: chapterMenu

        /// A ChapterItem.
        property var chapter: null
        readonly property bool canTranslate: page.novel !== null && !!page.novel.source_url
        /// Whether marking goes for every chapter picked, this one among them.
        readonly property bool several: chapter !== null && chapter.number in page.selected
                                        && page.selectedCount > 1
        readonly property var numbers: chapter === null ? []
            : several ? Object.keys(page.selected).map(Number) : [chapter.number]

        function show(chapter) {
            chapterMenu.chapter = chapter
            popup()
        }

        Controls.Action {
            text: "Read"
            icon.name: "document-preview"
            onTriggered: applicationWindow().openReader(page.novelKey, chapterMenu.chapter.number)
        }
        Controls.Action {
            text: "Read Original"
            icon.name: "languages"
            onTriggered: applicationWindow().openReader(page.novelKey, chapterMenu.chapter.number, true)
        }
        Controls.Action {
            text: "Open in Second Pane"
            icon.name: "view-split-left-right"
            onTriggered: applicationWindow().openBeside(page.novelKey, chapterMenu.chapter.number)
        }
        Controls.Action {
            text: "Set as Current Chapter"
            icon.name: "bookmark-new"
            enabled: chapterMenu.chapter !== null
                     && !(page.started && page.novel.resume_chapter === chapterMenu.chapter.number)
            onTriggered: applicationWindow().unwrap(Backend.setCurrentChapter(
                page.novelKey, chapterMenu.chapter.number))
        }
        Controls.MenuSeparator {}
        Controls.Action {
            text: chapterMenu.several ? "Mark " + page.selectedCount + " Chapters as Read" : "Mark as Read"
            icon.name: "mail-mark-read"
            enabled: chapterMenu.several || (chapterMenu.chapter !== null && !chapterMenu.chapter.read)
            onTriggered: page.mark(chapterMenu.numbers, true)
        }
        Controls.Action {
            text: chapterMenu.several ? "Mark " + page.selectedCount + " Chapters as Unread" : "Mark as Unread"
            icon.name: "mail-mark-unread"
            enabled: chapterMenu.several || (chapterMenu.chapter !== null
                     && (chapterMenu.chapter.read || chapterMenu.chapter.percent !== null))
            onTriggered: page.mark(chapterMenu.numbers, false)
        }
        Controls.Action {
            text: "Select"
            icon.name: "edit-select"
            enabled: chapterMenu.chapter !== null && !(chapterMenu.chapter.number in page.selected)
            onTriggered: page.toggleSelected(chapterMenu.chapter.number)
        }
        Controls.MenuSeparator {}
        Controls.Action {
            text: chapterMenu.chapter && chapterMenu.chapter.translations > 0 ? "Translate Again…" : "Translate…"
            icon.name: "view-refresh"
            enabled: chapterMenu.canTranslate
            onTriggered: applicationWindow().addJob(page.novel.source_url, chapterMenu.chapter.translations > 0,
                                                    chapterMenu.chapter.number, chapterMenu.chapter.number,
                                                    page.novel.scout_limit)
        }
        Controls.MenuSeparator {}
        Controls.Action {
            text: "Open on " + (page.novel ? applicationWindow().siteName(page.novel.site) : "Site")
            icon.name: "internet-services"
            enabled: chapterMenu.chapter !== null && !!chapterMenu.chapter.source_url
            onTriggered: Qt.openUrlExternally(chapterMenu.chapter.source_url)
        }
        Controls.Action {
            text: "Copy Link"
            icon.name: "edit-copy"
            enabled: chapterMenu.chapter !== null && !!chapterMenu.chapter.source_url
            onTriggered: applicationWindow().copyText(chapterMenu.chapter.source_url, "Link")
        }
    }

    footer: Controls.ToolBar {
        visible: page.selecting
        contentItem: RowLayout {
            spacing: Kirigami.Units.smallSpacing

            Controls.Label {
                Layout.fillWidth: true
                Layout.leftMargin: Kirigami.Units.smallSpacing
                text: page.selectedCount + " selected"
                elide: Text.ElideRight
            }
            Controls.ToolButton {
                text: "Select All"
                icon.name: "edit-select-all"
                display: Controls.AbstractButton.IconOnly
                onClicked: page.selectAll()
                Controls.ToolTip.text: text
                Controls.ToolTip.visible: hovered
                Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
            Controls.ToolButton {
                text: "Read"
                icon.name: "mail-mark-read"
                enabled: page.selectedCount > 0
                onClicked: page.markSelected(true)
                Controls.ToolTip.text: "Mark as read"
                Controls.ToolTip.visible: hovered
                Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
            Controls.ToolButton {
                text: "Unread"
                icon.name: "mail-mark-unread"
                enabled: page.selectedCount > 0
                onClicked: page.markSelected(false)
                Controls.ToolTip.text: "Mark as unread"
                Controls.ToolTip.visible: hovered
                Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
            Controls.ToolButton {
                text: "Stop Selecting"
                icon.name: "dialog-cancel"
                display: Controls.AbstractButton.IconOnly
                onClicked: page.endSelecting()
                Controls.ToolTip.text: text + " (Esc)"
                Controls.ToolTip.visible: hovered
                Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
        }
    }

    ListView {
        id: list
        model: page.detail ? page.detail.chapters : []

        LineWheelHandler { flickable: list }

        header: ColumnLayout {
            width: list.width
            spacing: Kirigami.Units.smallSpacing

            // The header lies above row 0 and grows upwards, out of view, as the title
            // loads; a view at the top goes along to keep it in sight.
            property real lastHeight: 0
            onHeightChanged: {
                if (Math.abs(list.contentY + lastHeight) < 2)
                    Qt.callLater(list.positionViewAtBeginning)
                lastHeight = height
            }

            Kirigami.Heading {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.largeSpacing
                Layout.bottomMargin: 0
                visible: page.novel !== null && !!page.novel.title
                text: page.novel ? (page.novel.title || "") : ""
                level: 3
                wrapMode: Text.Wrap
            }
            Controls.Label {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.largeSpacing
                Layout.topMargin: 0
                visible: page.novel !== null
                wrapMode: Text.Wrap
                opacity: 0.8
                text: page.novel
                    ? page.novel.site + " · " + page.novel.translated + " of "
                      + page.novel.chapters + " chapters translated"
                      + (page.started ? " · reading chapter " + page.novel.resume_chapter : "")
                    : ""
            }
            Kirigami.Separator { Layout.fillWidth: true }
        }

        delegate: Delegates.SubtitleDelegate {
            id: chapterRow
            required property var modelData
            readonly property var activity: page.activity[modelData.number] || null
            width: ListView.view.width
            readonly property bool picked: modelData.number in page.selected
            highlighted: page.selecting ? picked : page.current === modelData.number
            text: modelData.number + ". " + (modelData.translated_title || modelData.title)
            subtitle: {
                const read = modelData.percent !== null ? modelData.percent + "% read" : ""
                if (read !== "" && activity === null && modelData.translations > 0)
                    return read
                return (read !== "" ? read + " · " : "")
                       + (activity !== null ? activity.status
                          : modelData.translations === 0 ? "Not translated"
                          : modelData.translations === 1 ? "Translated"
                          : modelData.translations + " translations")
            }
            icon.name: modelData.translations > 0 ? "document-preview" : "document-edit-sign"
            onClicked: {
                if (modifiers & Qt.ShiftModifier)
                    page.selectTo(modelData.number)
                else if (page.selecting || (modifiers & Qt.ControlModifier))
                    page.toggleSelected(modelData.number)
                else
                    applicationWindow().openReader(page.novelKey, modelData.number)
            }
            onPressAndHold: chapterMenu.show(modelData)

            contentItem: RowLayout {
                spacing: Kirigami.Units.largeSpacing

                Item {
                    implicitWidth: Kirigami.Units.iconSizes.smallMedium
                    implicitHeight: Kirigami.Units.iconSizes.smallMedium

                    Kirigami.Icon {
                        anchors.fill: parent
                        visible: chapterRow.activity === null && !page.selecting
                        source: chapterRow.icon.name
                        selected: chapterRow.highlighted || chapterRow.down
                    }
                    Loader {
                        anchors.fill: parent
                        active: chapterRow.activity !== null && !page.selecting
                        sourceComponent: Controls.BusyIndicator { padding: 0 }
                    }
                    Loader {
                        anchors.centerIn: parent
                        active: page.selecting
                        // The row takes the clicks.
                        sourceComponent: Controls.CheckBox {
                            enabled: false
                            opacity: 1
                            checked: chapterRow.picked
                        }
                    }
                }
                Delegates.TitleSubtitle {
                    Layout.fillWidth: true
                    title: chapterRow.text
                    subtitle: chapterRow.subtitle
                    selected: chapterRow.highlighted || chapterRow.down
                    color: selected ? Kirigami.Theme.highlightedTextColor
                         : !chapterRow.modelData.read ? Kirigami.Theme.textColor
                         : Kirigami.ColorUtils.linearInterpolation(
                               Kirigami.Theme.textColor, Kirigami.Theme.backgroundColor, 0.4)
                    font: chapterRow.font
                }
            }

            /// The keys held when the row was pressed; clicks don't say.
            property int modifiers: Qt.NoModifier
            TapHandler {
                onPressedChanged: if (pressed) chapterRow.modifiers = point.modifiers
            }
            TapHandler {
                acceptedButtons: Qt.RightButton
                onTapped: chapterMenu.show(chapterRow.modelData)
            }
        }

        Kirigami.PlaceholderMessage {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: page.detail !== null && list.count === 0
            text: "No chapters yet"
        }
    }
}
