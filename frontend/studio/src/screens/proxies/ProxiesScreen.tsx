import { Plus, RefreshCw, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { useAddProxy, useDeleteProxy, useProxies } from "@/api";
import { AddProxy, ProxyTable } from "@/features/proxies";
import { Button, fade, IconButton, PageHeader, Panel } from "@/shared/ui";

export function ProxiesScreen() {
  const { t } = useTranslation("proxiesScreen");
  const proxies = useProxies();
  const add = useAddProxy();
  const remove = useDeleteProxy();
  const [adding, setAdding] = useState(false);
  const rows = proxies.data?.pages.flatMap((page) => page.items) ?? [];

  return (
    <div className="mx-auto grid max-w-6xl grid-cols-[minmax(0,1fr)] gap-6 p-8">
      <PageHeader
        title={t("title")}
        about={t("about")}
        actions={
          <>
            <IconButton
              icon={RefreshCw}
              label={t("refresh")}
              onClick={() => proxies.refetch()}
              disabled={proxies.isFetching}
            />
            <IconButton
              icon={adding ? X : Plus}
              label={adding ? t("close") : t("addSeed")}
              onClick={() => setAdding(!adding)}
            />
          </>
        }
      />
      <AnimatePresence initial={false}>
        {adding ? (
          <motion.div
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={fade}
            className="overflow-hidden"
          >
            <Panel title={t("newSeed")}>
              <AddProxy
                adding={add.isPending}
                onAdd={(seed) =>
                  add.mutate(seed, {
                    onSuccess: () => {
                      toast.success(t("added", { id: seed.id }));
                      setAdding(false);
                    },
                    onError: (error) =>
                      toast.error(
                        t("notAdded", { id: seed.id, reason: error.message }),
                      ),
                  })
                }
              />
            </Panel>
          </motion.div>
        ) : null}
      </AnimatePresence>
      <Panel>
        {proxies.isPending ? (
          <p className="animate-pulse px-6 py-10 text-center text-line">
            {t("loading")}
          </p>
        ) : null}
        {proxies.error ? (
          <p className="px-6 py-10 text-center text-fail">
            {proxies.error.message}
          </p>
        ) : null}
        {proxies.data ? (
          <ProxyTable
            proxies={rows}
            nowMs={Date.now()}
            onDelete={(id) =>
              remove.mutate(id, {
                onSuccess: () => toast.success(t("deleted", { id })),
                onError: (error) =>
                  toast.error(t("notDeleted", { id, reason: error.message })),
              })
            }
          />
        ) : null}
      </Panel>
      {proxies.hasNextPage ? (
        <Button
          onClick={() => proxies.fetchNextPage()}
          disabled={proxies.isFetchingNextPage}
          className="justify-self-center"
        >
          {t("loadMore")}
        </Button>
      ) : null}
    </div>
  );
}
