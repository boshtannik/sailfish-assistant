import QtQuick 2.6
import Sailfish.Silica 1.0

Page {
    id: page

    function submit() {
        var text = input.text
        if (text.trim().length === 0 || app.busy) return
        input.text = ""
        app.sendText(text)
    }

    SilicaListView {
        id: list
        anchors {
            top: parent.top
            left: parent.left
            right: parent.right
            bottom: inputPanel.top
        }
        clip: true
        model: app.messages

        header: Column {
            width: list.width

            PageHeader {
                title: qsTr("Sailfish Assistant")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: text.length > 0
                text: app.modelStatusText
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            Item { width: 1; height: Theme.paddingMedium }
        }

        delegate: ListItem {
            id: item
            width: list.width
            contentHeight: messageColumn.height + 2 * Theme.paddingMedium

            Column {
                id: messageColumn
                x: Theme.horizontalPageMargin
                y: Theme.paddingMedium
                width: parent.width - 2 * Theme.horizontalPageMargin
                spacing: Theme.paddingSmall

                Label {
                    text: modelData.role === "user" ? qsTr("You") : qsTr("Assistant")
                    color: Theme.highlightColor
                    font.pixelSize: Theme.fontSizeExtraSmall
                }

                Label {
                    width: parent.width
                    text: modelData.text
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    color: modelData.role === "user" ? Theme.primaryColor : Theme.secondaryColor
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                x: Theme.horizontalPageMargin
                width: list.width - 2 * Theme.horizontalPageMargin
                height: 1
                color: Theme.rgba(Theme.secondaryColor, 0.2)
            }
        }

        PullDownMenu {
            MenuItem {
                text: qsTr("About")
                onClicked: pageStack.push(app.aboutPage)
            }
            MenuItem {
                text: qsTr("Model settings")
                onClicked: pageStack.push(app.settingsPage)
            }
            MenuItem {
                text: qsTr("New chat")
                onClicked: app.clearChat()
            }
        }

        ViewPlaceholder {
            enabled: app.messages.length === 0
            text: qsTr("Your local assistant")
            hintText: app.modelStatusText.indexOf("Dev model") >= 0
                      ? qsTr("Try: timer 300 Tea break · note new Buy milk · notes")
                      : qsTr("Ask in natural language or use built-in commands")
        }

        VerticalScrollDecorator {}
    }

    Rectangle {
        id: inputPanel
        anchors {
            left: parent.left
            right: parent.right
            bottom: parent.bottom
        }
        height: inputColumn.height + 2 * Theme.paddingMedium
        color: Theme.rgba(Theme.primaryColor, 0.06)

        Column {
            id: inputColumn
            anchors {
                top: parent.top
                left: parent.left
                right: parent.right
                topMargin: Theme.paddingMedium
                leftMargin: Theme.horizontalPageMargin
                rightMargin: Theme.horizontalPageMargin
            }
            spacing: Theme.paddingSmall

            Label {
                width: parent.width
                wrapMode: Text.Wrap
                visible: app.errorText.length > 0
                text: app.errorText
                color: Theme.highlightColor
                font.pixelSize: Theme.fontSizeExtraSmall
            }

            Row {
                width: parent.width
                spacing: Theme.paddingSmall

                TextField {
                    id: input
                    width: parent.width - sendButton.width - parent.spacing
                    anchors.verticalCenter: parent.verticalCenter
                    placeholderText: app.busy ? qsTr("Thinking…") : qsTr("Message or command")
                    enabled: !app.busy
                    EnterKey.enabled: text.trim().length > 0 && !app.busy
                    EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                    EnterKey.onClicked: page.submit()
                }

                Button {
                    id: sendButton
                    anchors.verticalCenter: parent.verticalCenter
                    preferredWidth: Theme.buttonWidthExtraSmall
                    text: qsTr("Send")
                    enabled: input.text.trim().length > 0 && !app.busy
                    onClicked: page.submit()
                }
            }

            BusyIndicator {
                anchors.horizontalCenter: parent.horizontalCenter
                size: BusyIndicatorSize.Small
                visible: running
                running: app.busy
            }
        }
    }
}
