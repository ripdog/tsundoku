import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami

/// The job in progress, in two lines for the sidebar: what it is doing, and how far it is.
/// Click it for the job queue, or for the name review it waits for.
Controls.ItemDelegate {
    id: widget

    /// The job in progress, or null.
    property var job: null
    /// Only the sidebar's icons are shown.
    property bool collapsed: false

    readonly property var status: job !== null ? job.status : null
    readonly property bool counting: status !== null && status.total > 0
    readonly property string activity: status === null ? ""
        : job.state === "paused" ? "Paused"
        : job.state === "needs_review" ? "Review names"
        : ({ downloading: "Downloading", scouting: "Finding names",
             translating: "Translating" })[status.phase] || "Preparing"
    readonly property string count: counting ? status.done + "/" + status.total : ""

    visible: job !== null
    // The sidebar is as wide as its sections need, not this.
    implicitWidth: 0
    padding: Kirigami.Units.smallSpacing
    horizontalPadding: collapsed ? Kirigami.Units.smallSpacing : Kirigami.Units.largeSpacing
    onClicked: {
        if (job.state === "needs_review")
            applicationWindow().reviewNames(job.id)
        else
            applicationWindow().showJobs()
    }

    Accessible.name: "Job in progress: " + activity + " " + count

    Controls.ToolTip.visible: hovered
    Controls.ToolTip.delay: Kirigami.Units.toolTipDelay
    Controls.ToolTip.text: {
        if (status === null)
            return ""
        const title = job.translated_title || status.novel_translated_title || job.title || job.spec.url
        return title + "\n" + (status.activity || activity) + (count !== "" ? " (" + count + ")" : "")
    }

    contentItem: ColumnLayout {
        spacing: Kirigami.Units.smallSpacing

        RowLayout {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            Controls.Label {
                Layout.fillWidth: true
                visible: !widget.collapsed
                text: widget.activity
                font: Kirigami.Theme.smallFont
                elide: Text.ElideRight
                color: widget.job !== null && widget.job.state === "needs_review"
                    ? Kirigami.Theme.neutralTextColor : Kirigami.Theme.textColor
            }
            Controls.Label {
                Layout.fillWidth: widget.collapsed
                horizontalAlignment: Text.AlignHCenter
                visible: text !== ""
                // No room for more than how far it is.
                text: !widget.collapsed ? widget.count
                    : widget.counting ? Math.round(widget.status.progress * 100) + "%" : "…"
                font: Kirigami.Theme.smallFont
                opacity: 0.8
            }
        }
        Controls.ProgressBar {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            // Breeze's own is wider than the collapsed sidebar.
            implicitWidth: 0
            indeterminate: !widget.counting && widget.job !== null && widget.job.state === "running"
            value: widget.counting ? widget.status.progress : 0
        }
    }
}
