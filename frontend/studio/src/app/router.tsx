import { createBrowserRouter, Navigate } from "react-router";
import { OverviewScreen } from "@/screens/overview";
import { PlaygroundScreen } from "@/screens/playground";
import { ProxiesScreen } from "@/screens/proxies";
import { SeedsScreen } from "@/screens/seeds";
import { SystemScreen } from "@/screens/system";
import { TaskScreen } from "@/screens/task";
import { TasksScreen } from "@/screens/tasks";
import { Shell } from "./Shell";

/** Every screen of the console, each at its own address. */
export const router = createBrowserRouter([
  {
    element: <Shell />,
    children: [
      { index: true, element: <Navigate to="/overview" replace /> },
      { path: "overview", element: <OverviewScreen /> },
      { path: "playground", element: <PlaygroundScreen /> },
      { path: "tasks", element: <TasksScreen /> },
      { path: "tasks/:id", element: <TaskScreen /> },
      { path: "system", element: <SystemScreen /> },
      { path: "proxies", element: <ProxiesScreen /> },
      { path: "seeds", element: <Navigate to="/seeds/judge" replace /> },
      { path: "seeds/:kind", element: <SeedsScreen /> },
    ],
  },
]);
