import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami
import org.kde.kirigami.delegates as Delegates
import nz.tsundoku.app

/// Novels taken out of the library, to be restored or deleted for good.
Kirigami.ScrollablePage {
    id: page
    title: "Trash"

    property var novels: []

    function reload() {
        const value = applicationWindow().unwrap(Backend.trash())
        if (value !== null)
            novels = value
    }

    function novelTitle(novel) {
        return novel.translated_title || novel.title || novel.key
    }

    /// Asks whether to delete the `index`th novel for good.
    function confirmDeletion(index) {
        deleteDialog.novel = novels[index]
        deleteFiles.checked = false
        deleteDialog.open()
    }

    Component.onCompleted: reload()

    Connections {
        target: Backend
        function onLibraryChanged() { page.reload() }
    }

    Kirigami.Dialog {
        id: deleteDialog

        /// A TrashedNovel.
        property var novel: null

        title: "Delete Permanently?"
        padding: Kirigami.Units.largeSpacing
        preferredWidth: Kirigami.Units.gridUnit * 26
        standardButtons: Kirigami.Dialog.Cancel
        customFooterActions: [
            Kirigami.Action {
                text: "Delete Permanently"
                icon.name: "edit-delete"
                onTriggered: {
                    applicationWindow().unwrap(Backend.purgeNovel(
                        deleteDialog.novel.key, deleteFiles.visible && deleteFiles.checked))
                    deleteDialog.close()
                    // Its folder may be gone even if the rest failed.
                    page.reload()
                }
            }
        ]

        ColumnLayout {
            spacing: Kirigami.Units.largeSpacing

            Controls.Label {
                Layout.fillWidth: true
                // Or the dialog would be as wide as the text on one line.
                Layout.preferredWidth: Kirigami.Units.gridUnit * 24
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: deleteDialog.novel === null ? ""
                    : "“" + page.novelTitle(deleteDialog.novel) + "” will be deleted with its chapters, "
                      + "translations, names and reading places, here and on every device this library "
                      + "syncs with. This can't be undone."
            }
            Controls.CheckBox {
                id: deleteFiles
                Layout.fillWidth: true
                visible: deleteDialog.novel !== null && !!deleteDialog.novel.folder
                text: "Also delete its folder of text files on this computer"
            }
            Controls.Label {
                Layout.fillWidth: true
                visible: deleteFiles.visible
                Layout.preferredWidth: Kirigami.Units.gridUnit * 24
                wrapMode: Text.WrapAnywhere
                textFormat: Text.PlainText
                opacity: 0.7
                text: deleteDialog.novel ? (deleteDialog.novel.folder || "") : ""
            }
        }
    }

    ListView {
        id: list
        model: page.novels
        // Rows are not for choosing.
        currentIndex: -1

        LineWheelHandler { flickable: list }

        delegate: Delegates.SubtitleDelegate {
            id: row
            required property var modelData
            required property int index

            width: ListView.view.width
            icon.name: "story-editor"
            text: page.novelTitle(modelData)
            subtitle: modelData.chapters + (modelData.chapters === 1 ? " chapter" : " chapters")
                      + " · moved here " + applicationWindow().when(modelData.trashed_ms)
            // Only its buttons do anything.
            hoverEnabled: false
            down: false
            highlighted: false

            contentItem: RowLayout {
                spacing: Kirigami.Units.smallSpacing

                Delegates.IconTitleSubtitle {
                    Layout.fillWidth: true
                    icon: icon.fromControlsIcon(row.icon)
                    title: row.text
                    subtitle: row.subtitle
                    font: row.font
                }
                Controls.ToolButton {
                    text: "Restore"
                    icon.name: "edit-undo"
                    onClicked: applicationWindow().restoreNovel(row.modelData)
                }
                Controls.ToolButton {
                    text: "Delete Permanently…"
                    icon.name: "edit-delete"
                    display: page.width > Kirigami.Units.gridUnit * 34
                        ? Controls.AbstractButton.TextBesideIcon : Controls.AbstractButton.IconOnly
                    onClicked: page.confirmDeletion(row.index)
                    Controls.ToolTip.text: text
                    Controls.ToolTip.visible: hovered && display === Controls.AbstractButton.IconOnly
                    Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
                }
            }
        }

        Kirigami.PlaceholderMessage {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: list.count === 0
            icon.name: "user-trash"
            text: "The trash is empty"
            explanation: "Novels you move to the trash stay here until you restore them or delete them permanently."
        }
    }
}
