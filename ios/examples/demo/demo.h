// The demo's own two C functions, for App.swift.
#pragma once
#import "../../include/secant_ios.h"

UIView *_Nonnull demo_view(void) NS_RETURNS_RETAINED;
void demo_command(UIView *_Nonnull view, const char *_Nonnull command);
void demo_state(UIView *_Nonnull view, char *_Nonnull buffer, size_t size);
