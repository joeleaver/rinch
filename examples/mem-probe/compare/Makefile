# Builds the GTK 4 and Qt 6 copies of mem-probe's `monitor` scene into
# build/. They link the system's GTK and Qt. Without the -dev packages
# installed, fetch-dev-headers.sh puts them in a user-space prefix:
#
#   ./fetch-dev-headers.sh && make DEVROOT=$HOME/.local/opt/mem-probe-compare-dev
DEVROOT ?=
ifneq ($(DEVROOT),)
export PKG_CONFIG_PATH := $(DEVROOT)/usr/lib/x86_64-linux-gnu/pkgconfig:$(PKG_CONFIG_PATH)
endif
QT_LIBEXEC ?= $(shell pkg-config --variable=libexecdir Qt6Core)
# The tools come from qt6-base-dev-tools, under the system's libexec.
MOC ?= $(firstword $(wildcard $(QT_LIBEXEC)/moc /usr/lib/qt6/libexec/moc) moc)
RCC ?= $(firstword $(wildcard $(QT_LIBEXEC)/rcc /usr/lib/qt6/libexec/rcc) rcc)

CFLAGS ?= -O2 -g
CXXFLAGS ?= -O2 -g
WARN = -Wall -Wextra
B = build

all: $(B)/gtk4-monitor $(B)/qt-widgets-monitor $(B)/qt-quick-monitor

$(B):
	mkdir -p $(B)

$(B)/gtk4-monitor: gtk4-monitor.c scene.h | $(B)
	$(CC) $(CFLAGS) $(WARN) $(shell pkg-config --cflags gtk4) -o $@ $< $(shell pkg-config --libs gtk4) -lm

$(B)/qt-widgets-monitor: qt-widgets-monitor.cpp scene.h | $(B)
	$(CXX) $(CXXFLAGS) $(WARN) -fPIC $(shell pkg-config --cflags Qt6Widgets) -o $@ $< $(shell pkg-config --libs Qt6Widgets)

$(B)/qt-quick-monitor.moc: qt-quick-monitor.cpp | $(B)
	$(MOC) $< -o $@

$(B)/qrc_monitor.cpp: monitor.qrc monitor.qml | $(B)
	$(RCC) -name monitor $< -o $@

$(B)/qt-quick-monitor: qt-quick-monitor.cpp $(B)/qt-quick-monitor.moc $(B)/qrc_monitor.cpp scene.h
	$(CXX) $(CXXFLAGS) $(WARN) -fPIC -I$(B) $(shell pkg-config --cflags Qt6Quick) -o $@ $< $(B)/qrc_monitor.cpp $(shell pkg-config --libs Qt6Quick)

clean:
	rm -rf $(B)

.PHONY: all clean
