import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami
import nz.tsundoku.app

/// What can be done from anywhere in the app. The keys work with the menu closed too, so
/// their actions are the window's.
Controls.Menu {
    id: menu

    required property Controls.Action addJobAction
    required property Controls.Action continueAction
    required property Controls.Action quitAction

    /// The job in progress, or null.
    property var job: null
    property bool syncing: false

    onAboutToShow: {
        const status = JSON.parse(Backend.syncStatus())
        syncing = status.ok && status.value.configured
    }

    Controls.MenuItem { action: menu.addJobAction }
    Controls.MenuItem { action: menu.continueAction }
    Controls.MenuSeparator {}
    Controls.MenuItem {
        readonly property bool paused: menu.job !== null && menu.job.state === "paused"
        text: paused ? "Resume Job" : "Pause Job"
        icon.name: paused ? "media-playback-start" : "media-playback-pause"
        enabled: menu.job !== null
        onTriggered: applicationWindow().unwrap(
            Backend.jobAction(paused ? "resume" : "pause", menu.job.id))
    }
    Controls.MenuItem {
        text: "Sync Now"
        icon.name: "view-refresh"
        enabled: menu.syncing
        onTriggered: Backend.syncNow()
    }
    Controls.MenuItem {
        text: applicationWindow().importing ? "Importing…" : "Import Old Folders"
        icon.name: "document-import"
        enabled: !applicationWindow().importing
        onTriggered: applicationWindow().importFolders()
    }
    Controls.MenuSeparator {}
    Controls.MenuItem { action: menu.quitAction }
}
