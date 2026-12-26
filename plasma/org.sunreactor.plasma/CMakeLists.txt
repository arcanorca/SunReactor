cmake_minimum_required(VERSION 3.22)

project(sunreactor-plasma-panel VERSION 0.15.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

find_package(ECM 6.0 REQUIRED NO_MODULE)
find_package(KF6I18n REQUIRED)
list(APPEND CMAKE_MODULE_PATH ${ECM_MODULE_PATH})

include(KDEInstallDirs6)
include(KDECMakeSettings)
include(KDECompilerSettings NO_POLICY_SCOPE)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Qml Quick Network)
# Plasma is only needed to install the package; the plugin, its tests and the
# screenshot harness build without it (e.g. while KDE Frameworks are mid-update).
find_package(Plasma CONFIG QUIET)
# Compiles the translations; without it the widget is English.
find_package(Gettext QUIET)

qt_policy(SET QTP0001 NEW)

# Plasma 6 package
if (Plasma_FOUND)
    # Everything below package/ ships, here and in the installer: sources and
    # notes belong in tools/ and docs.
    install(
        DIRECTORY package/
        DESTINATION ${KDE_INSTALL_DATADIR}/plasma/plasmoids/org.sunreactor.plasma
    )
else()
    message(WARNING "Plasma not found: the plasmoid package will not be installed")
endif()

# QML C++ Backend Plugin
add_library(sunreactorplugin SHARED)

# Plasma reads a package's own contents/locale. The catalogs are compiled into
# the build folder, so a read-only source builds; whoever copies package/ adds
# them: cmake --install, setup and the release scripts.
set(SUNREACTOR_LOCALE_DIR ${CMAKE_CURRENT_BINARY_DIR}/locale
    CACHE PATH "Where the compiled translations are written")
if (Plasma_FOUND AND NOT SUNREACTOR_LOCALE_DIR STREQUAL ${CMAKE_CURRENT_SOURCE_DIR}/package/contents/locale)
    install(DIRECTORY ${SUNREACTOR_LOCALE_DIR}/
        DESTINATION ${KDE_INSTALL_DATADIR}/plasma/plasmoids/org.sunreactor.plasma/contents/locale)
endif()
if (Gettext_FOUND)
    set(domain plasma_applet_org.sunreactor.plasma)
    file(GLOB catalogs CONFIGURE_DEPENDS po/*/${domain}.po)
    set(compiled)
    foreach(catalog ${catalogs})
        get_filename_component(language ${catalog} DIRECTORY)
        get_filename_component(language ${language} NAME)
        set(folder ${SUNREACTOR_LOCALE_DIR}/${language}/LC_MESSAGES)
        add_custom_command(OUTPUT ${folder}/${domain}.mo
            COMMAND ${CMAKE_COMMAND} -E make_directory ${folder}
            COMMAND ${GETTEXT_MSGFMT_EXECUTABLE} -o ${folder}/${domain}.mo ${catalog}
            DEPENDS ${catalog}
            VERBATIM)
        list(APPEND compiled ${folder}/${domain}.mo)
    endforeach()
    add_custom_target(translations DEPENDS ${compiled})
    add_dependencies(sunreactorplugin translations)
else()
    message(WARNING "msgfmt not found (gettext): the widget will be English only")
endif()

target_sources(sunreactorplugin PRIVATE
    plugin/widgetlanguage.cpp
    plugin/widgetlanguage.h
    plugin/sunreactorclient.cpp
    plugin/sunreactorclient.h
    plugin/sunreactorclient_private.h
    plugin/sunreactorclient_commands.cpp
    plugin/sunreactorclient_queue.cpp
    plugin/sunreactorclient_transport.cpp
    plugin/sunreactorclient_status.cpp
    plugin/sunreactortypes.h
    plugin/themenormalize.cpp
    plugin/themenormalize.h
    plugin/popupresize.cpp
    plugin/popupresize.h
    plugin/pixelitems.cpp
    plugin/pixelitems.h
    plugin/pixelart.cpp
    plugin/pixelart.h
    plugin/glyphtables.cpp
    plugin/glyphtables.h
    plugin/dotmatrix.cpp
    plugin/dotmatrix.h
    plugin/iconfallback.cpp
)

# Drawn here, for icon themes that lack a name an icon-only control asks for.
set(fallback_icons arrow-down arrow-up configure view-refresh edit-undo window-close
    draw-watercolor dialog-warning object-locked)
list(TRANSFORM fallback_icons PREPEND plugin/icons/)
list(TRANSFORM fallback_icons APPEND .svg)
qt_add_resources(sunreactorplugin languages
    PREFIX /org/sunreactor/plasma
    BASE package/contents/data
    FILES package/contents/data/languages.tsv
)
qt_add_resources(sunreactorplugin fallback_icons
    PREFIX /org/sunreactor/plasma/icons
    BASE plugin/icons
    FILES ${fallback_icons}
)

target_include_directories(sunreactorplugin PUBLIC
    ${CMAKE_CURRENT_SOURCE_DIR}/plugin
)

target_link_libraries(sunreactorplugin
    PRIVATE
        KF6::I18n
        Qt6::Core
        Qt6::Gui
        Qt6::Qml
        Qt6::Quick
        Qt6::Network
)

target_compile_definitions(sunreactorplugin PRIVATE QT_NO_CAST_FROM_ASCII)

qt_add_qml_module(sunreactorplugin
    URI org.sunreactor.plasma
    VERSION 1.0
    OUTPUT_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR}/qml/org/sunreactor/plasma
)

if (TARGET sunreactorpluginplugin)
    set_target_properties(sunreactorpluginplugin PROPERTIES
        PREFIX "lib"
        # The backing library sits beside the plugin; no build prefix is baked in.
        INSTALL_RPATH "$ORIGIN"
    )
endif()

install(
    TARGETS sunreactorplugin sunreactorpluginplugin
    DESTINATION ${KDE_INSTALL_QMLDIR}/org/sunreactor/plasma
)

install(
    FILES
        ${CMAKE_CURRENT_BINARY_DIR}/qml/org/sunreactor/plasma/qmldir
        ${CMAKE_CURRENT_BINARY_DIR}/qml/org/sunreactor/plasma/sunreactorplugin.qmltypes
    DESTINATION ${KDE_INSTALL_QMLDIR}/org/sunreactor/plasma
)

install(
    FILES
        package/contents/icons/org.sunreactor.plasma.svg
        package/contents/icons/org.sunreactor.plasma-symbolic.svg
    DESTINATION ${KDE_INSTALL_ICONDIR}/hicolor/scalable/apps
)

include(CTest)

# Automated Test Target
if (BUILD_TESTING)
    find_package(Qt6 REQUIRED COMPONENTS Test)
    target_compile_definitions(sunreactorplugin PRIVATE SUNREACTOR_ENABLE_HARNESS)

    # Shader packs (package/contents/ui/skins/*/shaders/*.qsb) are committed, so the
    # widget needs no build tools. With qsb present, `make plasmoid_shaders` rebuilds
    # them from tools/shaders, and the test fails when a committed pack is stale.
    find_program(QSB_EXECUTABLE NAMES qsb
        HINTS "${QT6_INSTALL_PREFIX}/${QT6_INSTALL_BINS}" /usr/lib/qt6/bin)
    if (QSB_EXECUTABLE)
        add_custom_target(plasmoid_shaders
            COMMAND ${CMAKE_COMMAND} -E env QSB=${QSB_EXECUTABLE}
                    ${CMAKE_CURRENT_SOURCE_DIR}/tools/build_shaders.sh
            WORKING_DIRECTORY ${CMAKE_CURRENT_SOURCE_DIR}
            COMMENT "Rebuilding the shader packs with qsb"
            VERBATIM)
        add_test(NAME shader_packs_current
            COMMAND ${CMAKE_COMMAND} -E env QSB=${QSB_EXECUTABLE}
                    ${CMAKE_CURRENT_SOURCE_DIR}/tools/build_shaders.sh --check)
    endif()

    # Every language: complete, same placeholders, right plural forms.
    find_package(Python3 COMPONENTS Interpreter)
    if (Python3_FOUND)
        # Every weather object of the dreamcast skin whole inside its picture.
        find_program(MAGICK_EXECUTABLE NAMES magick)
        if (MAGICK_EXECUTABLE)
            add_test(NAME dreamcast_skin
                COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/tools/dreamcast/check_skin.py)
        endif()
        add_test(NAME test_translations
            COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/tools/check_translations.py)
        add_test(NAME test_settings_plain_text
            COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/tools/check_plain_text.py)
    endif()

    add_executable(test_sunreactorclient
        tests/test_sunreactorclient.cpp
        plugin/sunreactorclient.cpp
        plugin/sunreactorclient_commands.cpp
        plugin/sunreactorclient_queue.cpp
        plugin/sunreactorclient_transport.cpp
        plugin/sunreactorclient_status.cpp
        plugin/themenormalize.cpp
    )

    target_compile_definitions(test_sunreactorclient PRIVATE SUNREACTOR_ENABLE_HARNESS
        SUNREACTOR_STATUS_DENIED_FIXTURE="${CMAKE_CURRENT_SOURCE_DIR}/../../tests/fixtures/ipc/status_denied.json")

    target_include_directories(test_sunreactorclient PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/plugin
    )

    target_link_libraries(test_sunreactorclient PRIVATE
        Qt6::Core
        Qt6::Gui
        Qt6::Network
        Qt6::Test
    )

    add_executable(test_popup_resize
        tests/test_popup_resize.cpp
        plugin/popupresize.cpp
    )
    target_include_directories(test_popup_resize PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/plugin)
    target_link_libraries(test_popup_resize PRIVATE Qt6::Core Qt6::Gui Qt6::Qml Qt6::Quick Qt6::Test)
    add_test(NAME test_popup_resize COMMAND test_popup_resize)
    set_tests_properties(test_popup_resize PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

    # A CurveRenderer shape goes through components/CurveShape.qml (see there).
    add_test(NAME curve_shapes_shared
        COMMAND sh -c "test \"$(grep -rl Shape.CurveRenderer --include=*.qml .)\" = ./components/CurveShape.qml"
        WORKING_DIRECTORY ${CMAKE_CURRENT_SOURCE_DIR}/package/contents/ui)

    add_test(NAME test_sunreactorclient COMMAND test_sunreactorclient)
    set_tests_properties(test_sunreactorclient PROPERTIES
        ENVIRONMENT "XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

    # Dot-matrix primitives: glyph coverage and the pitch snapping rule (no QML).
    add_executable(test_dotmatrix
        tests/test_dotmatrix.cpp
        plugin/dotmatrix.cpp
        plugin/glyphtables.cpp
    )

    target_include_directories(test_dotmatrix PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/plugin
    )

    target_compile_definitions(test_dotmatrix PRIVATE
        FONTS_DIR="${CMAKE_CURRENT_SOURCE_DIR}/package/contents/fonts"
    )

    target_link_libraries(test_dotmatrix PRIVATE
        Qt6::Core
        Qt6::Gui
        Qt6::Qml
        Qt6::Quick
        Qt6::Test
    )

    add_test(NAME test_dotmatrix COMMAND test_dotmatrix)
    set_tests_properties(test_dotmatrix PROPERTIES
        ENVIRONMENT "QT_QPA_PLATFORM=offscreen;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

    # Pixel glyph layout regression: a daemon-controlled long label must not make
    # elision rescan the whole string once per character.
    add_executable(test_pixelart
        tests/test_pixelart.cpp
        plugin/pixelart.cpp
        plugin/pixelitems.cpp
        plugin/glyphtables.cpp
    )

    target_include_directories(test_pixelart PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/plugin
    )

    target_compile_definitions(test_pixelart PRIVATE
        FONTS_DIR="${CMAKE_CURRENT_SOURCE_DIR}/package/contents/fonts"
    )

    target_link_libraries(test_pixelart PRIVATE
        Qt6::Core
        Qt6::Gui
        Qt6::Qml
        Qt6::Quick
        Qt6::Test
    )

    add_test(NAME test_pixelart COMMAND test_pixelart)
    set_tests_properties(test_pixelart PROPERTIES
        ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

    # Theme engine tests: QML TestCase against the plugin in the build tree.
    find_program(QMLTESTRUNNER_EXECUTABLE NAMES qmltestrunner6 qmltestrunner
        HINTS "${QT6_INSTALL_PREFIX}/${QT6_INSTALL_BINS}" /usr/lib/qt6/bin)
    if (QMLTESTRUNNER_EXECUTABLE)
        add_test(NAME test_engine
            COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_engine.qml
                    -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
        set_tests_properties(test_engine PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

        # Shared data rules: day-curve lookups, display state, the terminal Displays control.
        add_test(NAME test_datarules
            COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_datarules.qml
                    -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
        set_tests_properties(test_datarules PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

        # The same rules under Turkish casing (i -> İ), which display ids must not follow.
        add_test(NAME test_datarules_tr
            COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_datarules.qml
                    -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
        set_tests_properties(test_datarules_tr PROPERTIES
            ENVIRONMENT "LC_ALL=tr_TR.UTF-8;QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

        # Copy-command field of the not-connected notice.
        add_test(NAME test_copycmd
            COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_copycmd.qml
                    -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
        set_tests_properties(test_copycmd PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

        # Theme picker: the button and the popover, clicks and keys (offscreen).
        add_test(NAME test_picker
            COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_picker.qml
                    -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
        set_tests_properties(test_picker PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

        # The popup's resize: what follows the window, limits, one write.
        add_test(NAME test_scale_resize
            COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_scale_resize.qml
                    -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
        set_tests_properties(test_scale_resize PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

        # Shared slider commit policy (CommitThrottle).
        add_test(NAME test_commit_throttle
            COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_commit_throttle.qml
                    -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
        set_tests_properties(test_commit_throttle PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

        # Pure desktop layout helper, compact tile, and mode-switching tests (no plasma-workspace required).
        add_test(NAME test_desktop_helper
            COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_desktop_helper.qml
                    -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
        set_tests_properties(test_desktop_helper PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

        find_file(SUNREACTOR_CONTAINMENT_LAYOUT_MANAGER_QMLDIR
            NAMES qmldir
            PATHS "${KDE_INSTALL_FULL_QMLDIR}/org/kde/plasma/private/containmentlayoutmanager"
                  "/usr/lib/qt6/qml/org/kde/plasma/private/containmentlayoutmanager"
            NO_DEFAULT_PATH)
        if (SUNREACTOR_CONTAINMENT_LAYOUT_MANAGER_QMLDIR)
            # Desktop layout thresholds, compact tile, and AppletsLayout container integration.
            add_test(NAME test_desktop_layout
                COMMAND ${QMLTESTRUNNER_EXECUTABLE} -input ${CMAKE_CURRENT_SOURCE_DIR}/tests/tst_desktop_layout.qml
                        -import ${CMAKE_CURRENT_BINARY_DIR}/qml)
            set_tests_properties(test_desktop_layout PROPERTIES
                ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;QML_IMPORT_PATH=${CMAKE_CURRENT_BINARY_DIR}/qml;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")
        endif()
    endif()

    if (Gettext_FOUND)
        add_executable(test_widgetlanguage tests/test_widgetlanguage.cpp tests/i18nstub.h)
        target_compile_definitions(test_widgetlanguage PRIVATE
            QML_IMPORT_DIR="${CMAKE_CURRENT_BINARY_DIR}/qml"
            PLASMA_UI_DIR="${CMAKE_CURRENT_SOURCE_DIR}/package/contents/ui"
            LOCALE_DIR="${SUNREACTOR_LOCALE_DIR}"
        )
        target_link_libraries(test_widgetlanguage PRIVATE Qt6::Qml Qt6::Test KF6::I18n)
        add_dependencies(test_widgetlanguage sunreactorpluginplugin)
        add_test(NAME test_widgetlanguage COMMAND test_widgetlanguage)
    endif()

    add_executable(test_cyberpunk_layout
        tests/test_cyberpunk_layout.cpp
        tests/i18nstub.h
    )

    target_compile_definitions(test_cyberpunk_layout PRIVATE
        QML_IMPORT_DIR="${CMAKE_CURRENT_BINARY_DIR}/qml"
        PLASMA_UI_DIR="${CMAKE_CURRENT_SOURCE_DIR}/package/contents/ui"
    )

    target_link_libraries(test_cyberpunk_layout PRIVATE
        Qt6::Core
        Qt6::Gui
        Qt6::Network
        Qt6::Qml
        Qt6::Quick
        Qt6::Test
    )

    add_test(NAME test_cyberpunk_layout COMMAND test_cyberpunk_layout)
    set_tests_properties(test_cyberpunk_layout PROPERTIES
        ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_SCALE_FACTOR=1.35;QT_FORCE_STDERR_LOGGING=1;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")

    # Every skin's Displays and LightCycle against a fake daemon.
    add_executable(test_skins
        tests/test_skins.cpp
        tests/i18nstub.h
    )

    target_compile_definitions(test_skins PRIVATE
        QML_IMPORT_DIR="${CMAKE_CURRENT_BINARY_DIR}/qml"
        PLASMA_UI_DIR="${CMAKE_CURRENT_SOURCE_DIR}/package/contents/ui"
    )

    target_link_libraries(test_skins PRIVATE
        Qt6::Core
        Qt6::Gui
        Qt6::Network
        Qt6::Qml
        Qt6::Quick
        Qt6::Test
    )

    # One test per skin, so each stays short and they run side by side.
    set(SUNREACTOR_SKINS native pixel instrument terminal casiodigital cyberpunk hackergreen macos
        nds nothing ps3 synthwave84 wii winxp xbox360)
    string(REPLACE ";" "," SUNREACTOR_SKIN_LIST "${SUNREACTOR_SKINS}")
    foreach(skin IN ITEMS common ${SUNREACTOR_SKINS})
        add_test(NAME test_skins_${skin} COMMAND test_skins)
        set_tests_properties(test_skins_${skin} PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_FORCE_STDERR_LOGGING=1;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test;SUNREACTOR_SKIN=${skin};SUNREACTOR_SKIN_LIST=${SUNREACTOR_SKIN_LIST}")
    endforeach()

    find_file(SUNREACTOR_CONTAINMENT_LAYOUT_MANAGER_QMLDIR
        NAMES qmldir
        PATHS "${KDE_INSTALL_FULL_QMLDIR}/org/kde/plasma/private/containmentlayoutmanager"
              "/usr/lib/qt6/qml/org/kde/plasma/private/containmentlayoutmanager"
        NO_DEFAULT_PATH)
    if (SUNREACTOR_CONTAINMENT_LAYOUT_MANAGER_QMLDIR)
        add_executable(test_desktop_layout_live
            tests/test_desktop_layout.cpp
        )

        target_compile_definitions(test_desktop_layout_live PRIVATE
            QML_IMPORT_DIR="${CMAKE_CURRENT_BINARY_DIR}/qml"
            PLASMA_UI_DIR="${CMAKE_CURRENT_SOURCE_DIR}/package/contents/ui"
        )

        target_link_libraries(test_desktop_layout_live PRIVATE
            Qt6::Core
            Qt6::Gui
            Qt6::Network
            Qt6::Qml
            Qt6::Quick
            Qt6::Test
        )

        add_test(NAME test_desktop_layout_live COMMAND test_desktop_layout_live)
        set_tests_properties(test_desktop_layout_live PROPERTIES
            ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_SCALE_FACTOR=1.0;QT_FORCE_STDERR_LOGGING=1;XDG_RUNTIME_DIR=/nonexistent/sunreactor-test")
    endif()
endif()
