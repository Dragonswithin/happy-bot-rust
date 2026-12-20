cmake_minimum_required(VERSION 3.20)
project(HappyBotDesktop LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_AUTOMOC ON)
find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_custom_target(portable ALL
    COMMAND "${Python3_EXECUTABLE}" -IB "${CMAKE_CURRENT_SOURCE_DIR}/stage-portable.py"
            "${CMAKE_CURRENT_BINARY_DIR}/portable" VERBATIM)
add_custom_target(tray ALL
    COMMAND "${Python3_EXECUTABLE}" -IB "${CMAKE_CURRENT_SOURCE_DIR}/tray-poses.py"
            "${CMAKE_CURRENT_BINARY_DIR}/tray" VERBATIM)
find_package(Qt6 6.4 REQUIRED COMPONENTS Core Gui Qml Widgets)
add_executable(happy-bot-ui bridge/main.cpp)
target_link_libraries(happy-bot-ui PRIVATE Qt6::Widgets Qt6::Qml)
add_library(happybotbridge MODULE bridge/client.cpp)
target_link_libraries(happybotbridge PRIVATE Qt6::Core Qt6::Gui Qt6::Qml)

# Only the Plasma layer-shell windows need a Wayland surface commit.
set(plasma_bridge happybotbridge)
find_package(KWayland 6 CONFIG QUIET)
if(TARGET Plasma::KWaylandClient)
    add_library(happybotbridge_plasma MODULE bridge/client.cpp)
    set_target_properties(happybotbridge_plasma PROPERTIES OUTPUT_NAME happybotbridge
        LIBRARY_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/plasma")
    target_link_libraries(happybotbridge_plasma PRIVATE Qt6::Core Qt6::Gui Qt6::Qml Plasma::KWaylandClient)
    target_compile_definitions(happybotbridge_plasma PRIVATE HAPPY_BOT_KWAYLAND)
    set(plasma_bridge happybotbridge_plasma)
endif()

set(package "share/plasma/plasmoids/io.github.dragonswithin.happybot.rust")
install(DIRECTORY plasmoid/ DESTINATION "${package}")
install(DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/portable/" DESTINATION "${package}/contents/portable")
install(DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/tray/" DESTINATION "${package}/contents/images/tray")
install(TARGETS happybotbridge LIBRARY DESTINATION "${package}/contents/portable/HappyBot/Bridge")
install(TARGETS happy-bot-ui RUNTIME DESTINATION libexec)
install(TARGETS ${plasma_bridge} LIBRARY DESTINATION "${package}/contents/ui/HappyBot/Bridge")
install(FILES io.github.dragonswithin.happybot.rust.desktop DESTINATION share/applications)
install(FILES app-io.github.dragonswithin.happybot.rust.service DESTINATION share/systemd/user)
install(FILES krunner/happy-bot.desktop DESTINATION share/krunner/dbusplugins)
install(PROGRAMS happy-bot-app DESTINATION bin)
