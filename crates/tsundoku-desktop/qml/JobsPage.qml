import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as Controls
import Qt.labs.qmlmodels
import org.kde.kirigami as Kirigami
import nz.tsundoku.app

/// The job queue, newest first: one job runs at a time; the rest wait their turn. Below
/// it, the finished jobs, loaded a few at a time as they are scrolled to.
Kirigami.ScrollablePage {
    id: page
    title: "Jobs"

    /// Jobs finished after this, while the page is open, keep their place in the queue
    /// until the page is opened again.
    readonly property int mark: Backend.finishMark()
    /// The jobs on show, by id: those in the queue, and the finished ones loaded.
    property var queued: ({})
    property var finished: ({})
    property int finishedTotal: 0
    property bool finishedShown: false
    readonly property int pageSize: 20
    /// How many finished jobs to load.
    property int finishedLimit: pageSize
    /// Stands in for a job whose card is going away.
    readonly property var noJob: ({
        id: 0, state: "", spec: { url: "" }, problem_counts: [],
        status: { total: 0, progress: 0, workers: {}, notices: [] }
    })

    readonly property var stateNames: ({
        waiting: "Waiting",
        held: "On hold",
        running: "Running",
        paused: "Paused",
        needs_review: "Needs name review",
        done: "Done",
        failed: "Failed",
        cancelled: "Cancelled"
    })

    function byId(jobs) {
        const result = {}
        for (const job of jobs)
            result[job.id] = job
        return result
    }

    /// Refreshes the queue, and the finished jobs if they changed: ones from before the
    /// mark only ever go (run again or removed), so their number tells.
    function reload() {
        const jobs = applicationWindow().unwrap(Backend.jobsSince(mark))
        const count = applicationWindow().unwrap(Backend.finishedJobs(mark, 0))
        if (jobs === null || count === null)
            return
        queued = byId(jobs)
        queuedIds = jobs.map(job => job.id)
        if (count.total !== finishedTotal) {
            finishedTotal = count.total
            loadFinished()
        } else {
            updateRows()
        }
    }

    function loadFinished() {
        const loaded = finishedShown
            ? applicationWindow().unwrap(Backend.finishedJobs(mark, finishedLimit)) : { jobs: [] }
        if (loaded !== null) {
            finished = byId(loaded.jobs)
            finishedIds = loaded.jobs.map(job => job.id)
        }
        updateRows()
    }

    /// Loads more finished jobs when the end of those loaded comes near.
    function loadMore() {
        if (!finishedShown || finishedLimit >= finishedTotal
            || list.contentY + list.height * 2 < list.originY + list.contentHeight)
            return
        finishedLimit += pageSize
        loadFinished()
    }

    function toggleFinished() {
        finishedShown = !finishedShown
        finishedLimit = pageSize
        loadFinished()
    }

    property var queuedIds: []
    property var finishedIds: []

    /// Makes the list's rows match the jobs, touching only those that differ: progress
    /// refreshes the cards in place, and the scroll position stays.
    function updateRows() {
        const wanted = queuedIds.map(id => ({ kind: "queued", jobId: id }))
        if (finishedTotal > 0)
            wanted.push({ kind: "header", jobId: 0 })
        wanted.push(...finishedIds.map(id => ({ kind: "finished", jobId: id })))

        const same = (row, other) => row.kind === other.kind && row.jobId === other.jobId
        wanted.forEach((row, index) => {
            let at = index
            while (at < rows.count && !same(rows.get(at), row))
                at++
            if (at >= rows.count)
                rows.insert(index, row)
            else if (at > index)
                rows.remove(index, at - index)
        })
        if (rows.count > wanted.length)
            rows.remove(wanted.length, rows.count - wanted.length)
    }

    /// Opens a finished job's novel in the reader, where it was left off.
    function readNow(job) {
        const detail = applicationWindow().unwrap(Backend.novel(job.novel))
        if (detail === null)
            return
        if (detail.novel.resume_chapter === null)
            applicationWindow().showPassiveNotification("No chapters have been downloaded yet")
        else
            applicationWindow().continueReading(detail.novel)
    }

    function englishTitle(job) {
        return job.translated_title || job.status.novel_translated_title || ""
    }

    /// "Network errors: 3 · Content refusals: 1"
    function problems(job) {
        return job.problem_counts
            .map(problem => problem.label.charAt(0).toUpperCase() + problem.label.slice(1) + ": " + problem.count)
            .join(" · ")
    }

    function act(action, id) {
        applicationWindow().unwrap(Backend.jobAction(action, id))
    }

    function summary(job) {
        if (job.state === "done")
            return job.chapters_translated
                   + (job.chapters_translated === 1 ? " chapter" : " chapters")
                   + " translated, " + job.chapters_downloaded + " in the library"
        if (job.state === "failed")
            return job.error || "Failed"
        return job.status.activity || ""
    }

    actions: [
        Kirigami.Action {
            text: "Add Job"
            icon.name: "list-add"
            onTriggered: applicationWindow().addJob()
        }
    ]

    Component.onCompleted: reload()

    Connections {
        target: Backend
        function onQueueChanged() { page.reload() }
    }

    component JobCard: Kirigami.AbstractCard {
        id: card
        required property var job
        readonly property bool active: ["running", "paused", "needs_review"].includes(job.state)
        readonly property bool finished: ["done", "failed", "cancelled"].includes(job.state)

        width: list.rowWidth

        contentItem: ColumnLayout {
            spacing: Kirigami.Units.smallSpacing

            RowLayout {
                id: titleRow
                Layout.fillWidth: true
                readonly property string english: page.englishTitle(card.job)
                // The original title follows the English one when both fit.
                readonly property bool showOriginal: english !== "" && !!card.job.title
                    && heading.implicitWidth + original.implicitWidth + stateChip.implicitWidth
                       + spacing * 2 <= width

                Kirigami.Heading {
                    id: heading
                    Layout.fillWidth: !titleRow.showOriginal
                    level: 4
                    elide: Text.ElideRight
                    text: titleRow.english || card.job.title || card.job.spec.url
                }
                Controls.Label {
                    id: original
                    Layout.fillWidth: true
                    visible: titleRow.showOriginal
                    elide: Text.ElideRight
                    opacity: 0.7
                    text: card.job.title || ""
                }
                Kirigami.Chip {
                    id: stateChip
                    text: page.stateNames[card.job.state] || card.job.state
                    checkable: false
                    closable: false
                    icon.name: card.job.state === "failed" ? "dialog-error"
                               : card.job.state === "done" ? "dialog-ok"
                               : card.job.state === "needs_review" ? "im-user" : ""
                }
            }

            Controls.Label {
                Layout.fillWidth: true
                visible: !!card.job.title
                elide: Text.ElideMiddle
                opacity: 0.7
                text: card.job.spec.url
                      + (card.job.spec.start || card.job.spec.end
                         ? " · chapters " + (card.job.spec.start || 1) + "–" + (card.job.spec.end || "end") : "")
                      + (card.job.spec.retranslate ? " · translating again" : "")
            }

            Controls.ProgressBar {
                Layout.fillWidth: true
                visible: card.active && card.job.status.total > 0
                from: 0
                to: 1
                value: card.job.status.progress
            }

            Controls.Label {
                Layout.fillWidth: true
                visible: text !== ""
                wrapMode: Text.Wrap
                text: page.summary(card.job)
                      + (card.active && card.job.status.total > 0
                         ? " (" + card.job.status.done + " of " + card.job.status.total + ")" : "")
                color: card.job.state === "failed" ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
            }

            Repeater {
                model: card.active ? Object.values(card.job.status.workers) : []
                delegate: Controls.Label {
                    required property var modelData
                    Layout.fillWidth: true
                    text: "• Chapter " + modelData.chapter + ", " + modelData.detail
                    opacity: 0.8
                    elide: Text.ElideRight
                }
            }

            Controls.Label {
                Layout.fillWidth: true
                visible: card.job.problem_counts.length > 0
                wrapMode: Text.Wrap
                color: Kirigami.Theme.neutralTextColor
                text: page.problems(card.job)
            }

            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: card.job.state === "needs_review"
                type: Kirigami.MessageType.Information
                text: card.job.status.review_error
                      ? "The names could not be read: " + card.job.status.review_error
                      : "Check the character names before translation starts."
                actions: [
                    Kirigami.Action {
                        text: "Review Names"
                        icon.name: "document-edit"
                        onTriggered: applicationWindow().reviewNames(card.job.id)
                    }
                ]
            }

            Controls.Label {
                Layout.fillWidth: true
                visible: card.job.status.notices.length > 0 && !card.finished
                wrapMode: Text.Wrap
                opacity: 0.8
                color: card.job.status.notices.length > 0
                       && card.job.status.notices[card.job.status.notices.length - 1].error
                       ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.neutralTextColor
                text: card.job.status.notices.length > 0
                      ? card.job.status.notices[card.job.status.notices.length - 1].message
                        + (card.job.status.notices.length > 1
                           ? " (" + card.job.status.notices.length + " notices)" : "")
                      : ""
            }

            Kirigami.ActionToolBar {
                Layout.fillWidth: true
                alignment: Qt.AlignRight
                actions: [
                    Kirigami.Action {
                        text: card.job.state === "waiting" ? "Hold" : "Pause"
                        icon.name: "media-playback-pause"
                        visible: ["waiting", "running", "needs_review"].includes(card.job.state)
                        onTriggered: page.act("pause", card.job.id)
                    },
                    Kirigami.Action {
                        text: "Resume"
                        icon.name: "media-playback-start"
                        visible: ["held", "paused"].includes(card.job.state)
                        onTriggered: page.act("resume", card.job.id)
                    },
                    Kirigami.Action {
                        text: "Cancel"
                        icon.name: "dialog-cancel"
                        visible: !card.finished
                        onTriggered: page.act("cancel", card.job.id)
                    },
                    Kirigami.Action {
                        text: "Read Now"
                        icon.name: "media-playback-start"
                        visible: card.finished && !!card.job.novel
                        onTriggered: page.readNow(card.job)
                    },
                    Kirigami.Action {
                        text: "Run Again"
                        icon.name: "view-refresh"
                        visible: card.finished
                        onTriggered: page.act("retry", card.job.id)
                    },
                    Kirigami.Action {
                        text: "Remove"
                        icon.name: "list-remove"
                        visible: !card.active
                        onTriggered: page.act("remove", card.job.id)
                    }
                ]
            }
        }
    }

    ListModel {
        id: rows
    }

    ListView {
        id: list
        model: rows
        spacing: Kirigami.Units.largeSpacing
        readonly property real rowWidth: width - leftMargin - rightMargin
        leftMargin: Kirigami.Units.largeSpacing
        rightMargin: Kirigami.Units.largeSpacing
        topMargin: Kirigami.Units.largeSpacing
        bottomMargin: Kirigami.Units.largeSpacing
        onContentYChanged: Qt.callLater(page.loadMore)
        onContentHeightChanged: Qt.callLater(page.loadMore)
        onHeightChanged: Qt.callLater(page.loadMore)

        delegate: DelegateChooser {
            role: "kind"

            DelegateChoice {
                roleValue: "queued"
                JobCard {
                    required property int jobId
                    job: page.queued[jobId] ?? page.noJob
                }
            }
            DelegateChoice {
                roleValue: "finished"
                JobCard {
                    required property int jobId
                    job: page.finished[jobId] ?? page.noJob
                }
            }
            DelegateChoice {
                roleValue: "header"
                Controls.ItemDelegate {
                    width: list.rowWidth
                    text: "Finished Jobs (" + page.finishedTotal + ")"
                    icon.name: page.finishedShown ? "go-down" : "go-next"
                    font.bold: true
                    Accessible.role: Accessible.Button
                    Accessible.name: text + (page.finishedShown ? ", expanded" : ", collapsed")
                    onClicked: page.toggleFinished()
                }
            }
        }

        Kirigami.PlaceholderMessage {
            anchors.centerIn: parent
            width: parent.width - Kirigami.Units.gridUnit * 4
            visible: page.queuedIds.length === 0 && !page.finishedShown
            icon.name: "view-task"
            text: page.finishedTotal > 0 ? "No jobs waiting or running" : "No jobs"
            explanation: "Jobs download a novel's chapters, find character names and translate them. They run one at a time."
            helpfulAction: Kirigami.Action {
                text: "Add Job"
                icon.name: "list-add"
                onTriggered: applicationWindow().addJob()
            }
        }
    }
}
