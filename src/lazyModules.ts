/** Módulos pesados em chunks lazy, compartilhados pelo shell e pelas views.
 *  O flyout do tray e a primeira pintura nunca os baixam; carregam só na aba
 *  correspondente, com o loading padrão do app como fallback.
 */
import { lazy } from "react";

export const DiskAnalyzer = lazy(() => import("./DiskAnalyzer").then(module => ({ default: module.DiskAnalyzer })));
export const DiskCleanup = lazy(() => import("./DiskCleanup").then(module => ({ default: module.DiskCleanup })));
export const DiskFlow = lazy(() => import("./DiskFlow").then(module => ({ default: module.DiskFlow })));
export const FileExplorer = lazy(() => import("./FileExplorer").then(module => ({ default: module.FileExplorer })));
export const SubscriptionUsage = lazy(() => import("./SubscriptionUsage").then(module => ({ default: module.SubscriptionUsage })));
export const ServicesHub = lazy(() => import("./ServicesHub").then(module => ({ default: module.ServicesHub })));
export const UninstallHub = lazy(() => import("./UninstallHub").then(module => ({ default: module.UninstallHub })));
export const NetworkSecurity = lazy(() => import("./NetworkSecurity").then(module => ({ default: module.NetworkSecurity })));
export const SecurityHub = lazy(() => import("./SecurityHub").then(module => ({ default: module.SecurityHub })));
export const BetaHub = lazy(() => import("./BetaHub").then(module => ({ default: module.BetaHub })));
export const WindowSwitcher = lazy(() => import("./WindowSwitcher").then(module => ({ default: module.WindowSwitcher })));
export const LauncherWindow = lazy(() => import("./LauncherWindow").then(module => ({ default: module.LauncherWindow })));
export const TrayFlyout = lazy(() => import("./TrayFlyout").then(module => ({ default: module.TrayFlyout })));
export const ShellTopBar = lazy(() => import("./ShellTopBar").then(module => ({ default: module.ShellTopBar })));
export const ShellDock = lazy(() => import("./ShellDock").then(module => ({ default: module.ShellDock })));
export const AssistantHub = lazy(() => import("./assistant/AssistantHub").then(module => ({ default: module.AssistantHub })));
export const AssistantFab = lazy(() => import("./assistant/AssistantFab").then(module => ({ default: module.AssistantFab })));
export const AssistantOverlay = lazy(() => import("./assistant/AssistantOverlay").then(module => ({ default: module.AssistantOverlay })));
export const VoiceModelSelector = lazy(() => import("./assistant/VoiceModelSelector").then(module => ({ default: module.VoiceModelSelector })));
