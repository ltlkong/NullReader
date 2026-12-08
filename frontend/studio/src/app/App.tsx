import { MotionConfig } from "motion/react";
import { ErrorBoundary } from "react-error-boundary";
import { RouterProvider } from "react-router";
import { Toaster } from "sonner";
import { ApiProvider } from "@/api";
import { Failure } from "./Failure";
import { router } from "./router";

export function App() {
  return (
    <ErrorBoundary FallbackComponent={Failure}>
      <MotionConfig reducedMotion="user">
        <ApiProvider>
          <RouterProvider router={router} />
          <Toaster position="bottom-center" />
        </ApiProvider>
      </MotionConfig>
    </ErrorBoundary>
  );
}
