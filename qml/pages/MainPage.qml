import QtQuick 2.6
import Sailfish.Silica 1.0

Page {
    id: page

    // Sticky-bottom behaviour:
    // - user at the bottom (or first load) => keep following new content;
    // - user scrolled/flicked up into history => leave the viewport alone.
    property bool stickToBottom: true
    property bool userScrolling: false
    property bool menuOpen: false

    function scheduleScrollToBottom() {
        if (page.stickToBottom && !page.userScrolling)
            scrollTimer.restart()
    }

    Timer {
        id: scrollTimer
        interval: 80
        repeat: false
        onTriggered: {
            if (page.stickToBottom && !page.userScrolling)
                list.positionViewAtEnd()
        }
    }

    Connections {
        target: app
        onMessagesChanged: {
            if (app.messages.length === 0) {
                page.userScrolling = false
                page.stickToBottom = true
            }
            page.scheduleScrollToBottom()
        }
        onListeningChanged: page.scheduleScrollToBottom()
        onTranscribingChanged: page.scheduleScrollToBottom()
        onSpeakingChanged: page.scheduleScrollToBottom()
    }

    Component.onCompleted: {
        page.stickToBottom = true
        page.scheduleScrollToBottom()
    }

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
            bottom: bottomDock.top
        }
        clip: true
        model: app.messages
        onCountChanged: page.scheduleScrollToBottom()
        onHeightChanged: if (app.messages.length > 0) page.scheduleScrollToBottom()
        onContentHeightChanged: if (app.messages.length > 0) page.scheduleScrollToBottom()
        onMovementStarted: page.userScrolling = true
        onMovementEnded: {
            page.userScrolling = false
            page.stickToBottom = list.atYEnd
            if (page.stickToBottom)
                page.scheduleScrollToBottom()
        }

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

                Item {
                    width: parent.width
                    height: roleLabel.height

                    Label {
                        id: roleLabel
                        anchors.verticalCenter: parent.verticalCenter
                        text: modelData.role === "user" ? qsTr("You") : qsTr("Assistant")
                        color: Theme.highlightColor
                        font.pixelSize: Theme.fontSizeExtraSmall
                    }

                    IconButton {
                        visible: modelData.role === "assistant"
                        anchors {
                            right: parent.right
                            verticalCenter: parent.verticalCenter
                        }
                        width: Theme.itemSizeExtraSmall
                        height: Theme.itemSizeExtraSmall
                        icon.source: "image://theme/icon-m-speaker-on"
                        icon.sourceSize.width: Theme.iconSizeSmall
                        icon.sourceSize.height: Theme.iconSizeSmall
                        onClicked: app.speakMessage(modelData.text)
                    }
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



        ViewPlaceholder {
            enabled: app.messages.length === 0
            text: qsTr("Your local assistant")
            hintText: qsTr("Try: set a timer for 5 minutes · write note buy milk · what time is it?")
        }

        VerticalScrollDecorator {}
    }

    Column {
        id: bottomDock
        anchors {
            left: parent.left
            right: parent.right
            bottom: parent.bottom
            bottomMargin: Theme.paddingSmall
        }
        spacing: 0

        Rectangle {
            id: inputPanel
            width: parent.width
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

                Row {
                    width: parent.width
                    spacing: Theme.paddingSmall
                    visible: app.speaking

                    IconButton {
                        width: Theme.itemSizeSmall
                        height: Theme.itemSizeSmall
                        icon.source: "image://theme/icon-m-stop"
                        icon.sourceSize.width: Theme.iconSizeSmall
                        icon.sourceSize.height: Theme.iconSizeSmall
                        onClicked: app.stopSpeech()
                    }

                    Label {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Speaking — tap to stop")
                        color: Theme.highlightColor
                        font.pixelSize: Theme.fontSizeExtraSmall
                    }
                }

                Label {
                    width: parent.width
                    wrapMode: Text.Wrap
                    visible: app.errorText.length > 0
                    text: app.errorText
                    color: Theme.highlightColor
                    font.pixelSize: Theme.fontSizeExtraSmall
                }

                Label {
                    width: parent.width
                    visible: app.listening || app.transcribing
                    text: app.listening
                          ? qsTr("Listening… release to send")
                          : qsTr("Recognizing speech…")
                    color: Theme.highlightColor
                    font.pixelSize: Theme.fontSizeExtraSmall
                }

                Row {
                    width: parent.width
                    spacing: Theme.paddingSmall

                    IconButton {
                        id: micButton
                        width: Theme.itemSizeMedium
                        height: Theme.itemSizeMedium
                        anchors.verticalCenter: parent.verticalCenter
                        enabled: !app.busy && !app.transcribing
                        highlighted: app.listening
                        icon.source: app.listening
                                     ? "image://theme/icon-m-mic-mute"
                                     : "image://theme/icon-m-mic"
                        icon.sourceSize.width: Theme.iconSizeMedium
                        icon.sourceSize.height: Theme.iconSizeMedium
                        onPressed: app.startRecording()
                        onReleased: app.stopRecording()
                    }

                    TextField {
                        id: input
                        width: parent.width - micButton.width - sendButton.width - 2 * parent.spacing
                        anchors.verticalCenter: parent.verticalCenter
                        placeholderText: app.busy
                                         ? qsTr("Thinking…")
                                         : (app.listening
                                            ? qsTr("Listening…")
                                            : (app.transcribing ? qsTr("Recognizing…") : qsTr("Message")))
                        enabled: !app.busy
                        EnterKey.enabled: text.trim().length > 0 && !app.busy
                        EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                        EnterKey.onClicked: page.submit()
                        onActiveFocusChanged: if (activeFocus) page.menuOpen = false
                    }

                    IconButton {
                        id: sendButton
                        width: Theme.itemSizeMedium
                        height: Theme.itemSizeMedium
                        anchors.verticalCenter: parent.verticalCenter
                        enabled: input.text.trim().length > 0 && !app.busy && !app.listening && !app.transcribing
                        icon.source: "image://theme/icon-m-send"
                        icon.sourceSize.width: Theme.iconSizeMedium
                        icon.sourceSize.height: Theme.iconSizeMedium
                        onClicked: page.submit()
                    }
                }

                BusyIndicator {
                    anchors.horizontalCenter: parent.horizontalCenter
                    size: BusyIndicatorSize.Small
                    visible: app.busy || app.transcribing
                    running: app.busy || app.transcribing
                }
            }
        }
        Rectangle {
            id: optionsDrawer
            width: parent.width
            height: page.menuOpen ? optionsColumn.height : drawerHandle.height
            clip: true
            z: 2
            color: page.menuOpen ? Theme.rgba(Theme.primaryColor, 0.08) : "transparent"

            Rectangle {
                width: parent.width
                height: 1
                color: Theme.rgba(Theme.secondaryColor, 0.35)
                z: 3
            }

            Behavior on height {
                NumberAnimation { duration: 160; easing.type: Easing.OutQuad }
            }

            Column {
                id: optionsColumn
                width: parent.width

                Rectangle {
                    id: drawerHandle
                    width: parent.width
                    height: Theme.itemSizeExtraSmall
                    color: "transparent"

                    Rectangle {
                        anchors.centerIn: parent
                        width: Theme.itemSizeSmall
                        height: 5
                        radius: 2.5
                        color: Theme.primaryColor
                    }

                    MouseArea {
                        anchors.fill: parent
                        preventStealing: true
                        property real pressY: 0
                        property bool moved: false
                        onPressed: {
                            pressY = mouse.y
                            moved = false
                        }
                        onPositionChanged: {
                            if (!pressed) return
                            if (mouse.y - pressY < -24) {
                                page.menuOpen = true
                                moved = true
                            } else if (mouse.y - pressY > 24) {
                                page.menuOpen = false
                                moved = true
                            }
                        }
                        onCanceled: moved = true
                        onClicked: {
                            if (!moved) page.menuOpen = !page.menuOpen
                        }
                    }
                }
                MenuItem {
                    width: parent.width
                    text: qsTr("Extensions")
                    onClicked: {
                        page.menuOpen = false
                        pageStack.push(app.extensionsPage)
                    }
                }
                MenuItem {
                    width: parent.width
                    text: qsTr("Models & voice")
                    onClicked: {
                        page.menuOpen = false
                        pageStack.push(app.modelsPage)
                    }
                }
                MenuItem {
                    width: parent.width
                    text: qsTr("About")
                    onClicked: {
                        page.menuOpen = false
                        pageStack.push(app.aboutPage)
                    }
                }
                MenuItem {
                    width: parent.width
                    text: qsTr("New chat")
                    onClicked: {
                        page.menuOpen = false
                        app.clearChat()
                    }
                }
                Item { width: 1; height: Theme.paddingSmall }
            }
        }
    }

}
