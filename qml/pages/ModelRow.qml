import QtQuick 2.6
import Sailfish.Silica 1.0

Item {
    id: root
    property var item: null
    width: parent ? parent.width : 0
    height: row.height + 2 * Theme.paddingMedium

    function detailText() {
        if (!item) return ""
        var parts = []
        if (item.lang_name) parts.push(item.lang_name)
        parts.push("" + item.size)
        if (item.recommended) parts.push(qsTr("recommended"))
        if (item.downloaded) {
            parts.push(item.shared ? qsTr("available from shared storage") : qsTr("downloaded"))
        }
        return parts.join(" · ")
    }

    Rectangle {
        anchors.fill: parent
        color: item && item.selected ? Theme.rgba(Theme.highlightColor, 0.10) : "transparent"
    }

    Column {
        id: row
        x: Theme.horizontalPageMargin
        y: Theme.paddingMedium
        width: parent.width - 2 * Theme.horizontalPageMargin
        spacing: Theme.paddingSmall

        Row {
            width: parent.width
            spacing: Theme.paddingSmall

            Column {
                width: parent.width - actionColumn.width - parent.spacing
                spacing: Theme.paddingSmall / 2

                Label {
                    width: parent.width
                    text: item ? item.name : ""
                    color: item && item.selected ? Theme.highlightColor : Theme.primaryColor
                    font.pixelSize: Theme.fontSizeSmall
                    truncationMode: TruncationMode.Fade
                }

                Label {
                    width: parent.width
                    text: item ? item.description : ""
                    wrapMode: Text.Wrap
                    color: Theme.secondaryColor
                    font.pixelSize: Theme.fontSizeExtraSmall
                }

                Label {
                    width: parent.width
                    text: detailText()
                    color: item && item.selected ? Theme.highlightColor : Theme.secondaryColor
                    font.pixelSize: Theme.fontSizeExtraSmall
                    truncationMode: TruncationMode.Fade
                }

                Label {
                    width: parent.width
                    visible: item && item.error
                    text: item && item.error ? item.error : ""
                    wrapMode: Text.Wrap
                    color: Theme.highlightColor
                    font.pixelSize: Theme.fontSizeExtraSmall
                }

                ProgressBar {
                    width: parent.width
                    visible: item && item.downloading
                    value: item ? item.progress / 100.0 : 0
                    label: item && item.downloading ? (item.progress + "%") : ""
                }
            }

            Column {
                id: actionColumn
                width: Theme.buttonWidthExtraSmall + Theme.paddingMedium
                spacing: Theme.paddingSmall

                Button {
                    anchors.horizontalCenter: parent.horizontalCenter
                    visible: item && !item.downloaded && !item.downloading
                    text: qsTr("Download")
                    preferredWidth: Theme.buttonWidthExtraSmall
                    onClicked: app.downloadModel(item.id)
                }

                Button {
                    anchors.horizontalCenter: parent.horizontalCenter
                    visible: item && item.downloading
                    text: qsTr("Cancel")
                    preferredWidth: Theme.buttonWidthExtraSmall
                    onClicked: app.cancelDownload(item.id)
                }

                Button {
                    anchors.horizontalCenter: parent.horizontalCenter
                    visible: item && item.downloaded && !item.selected
                    text: qsTr("Use")
                    preferredWidth: Theme.buttonWidthExtraSmall
                    onClicked: app.selectModel(item.id)
                }

                Label {
                    anchors.horizontalCenter: parent.horizontalCenter
                    visible: item && item.downloaded && item.selected
                    text: qsTr("In use")
                    color: Theme.highlightColor
                    font.pixelSize: Theme.fontSizeExtraSmall
                }

                Button {
                    anchors.horizontalCenter: parent.horizontalCenter
                    visible: item && item.downloaded && item.owned && !item.downloading
                    text: qsTr("Remove")
                    preferredWidth: Theme.buttonWidthExtraSmall
                    onClicked: app.deleteModel(item.id)
                }
            }
        }
    }

    Rectangle {
        anchors.bottom: parent.bottom
        x: Theme.horizontalPageMargin
        width: parent.width - 2 * Theme.horizontalPageMargin
        height: 1
        color: Theme.rgba(Theme.secondaryColor, 0.2)
    }
}
