import React from 'react';
import { CheckCircle2, Loader2, AlertCircle, ChevronRight } from 'lucide-react';

export type StepState = 'pending' | 'in-progress' | 'completed' | 'error';

export interface ProgressStep {
  title: string;
  description: string;
  state: StepState;
}

interface ProgressStepsProps {
  steps: ProgressStep[];
  showNumbers?: boolean;
  compact?: boolean;
}

export const ProgressSteps: React.FC<ProgressStepsProps> = ({
  steps,
  showNumbers = false,
  compact = false,
}) => {
  const completedSteps = steps.filter((s) => s.state === 'completed').length;
  const progressPercent = steps.length > 0 ? (completedSteps / steps.length) * 100 : 0;

  return (
    <div className="w-full space-y-3">
      {/* Progress Bar */}
      <div className="w-full h-1.5 bg-surface rounded-full overflow-hidden border border-border">
        <div
          className="h-full bg-gradient-to-r from-primary via-secondary to-primary transition-all duration-500"
          style={{ width: `${progressPercent}%` }}
        />
      </div>

      <div className="text-[10px] font-mono text-text-muted mb-1 flex justify-between">
        <span>{completedSteps}/{steps.length} steps completed</span>
        <span>{Math.round(progressPercent)}%</span>
      </div>

      {/* Steps List */}
      <div className="space-y-2">
        {steps.map((step, idx) => {
          const isCurrent = idx === 0 && step.state === 'in-progress';
          const isLast = idx === steps.length - 1;

          return (
            <div
              key={idx}
              className={`flex items-start space-x-2.5 p-2.5 rounded-xl border transition-all duration-200 ${
                step.state === 'in-progress'
                  ? 'bg-primary/10 border-primary/50 shadow-sm shadow-primary/5'
                  : step.state === 'completed'
                  ? 'bg-surface/30 border-secondary/20'
                  : 'bg-transparent border-transparent opacity-60'
              }`}
            >
              {/* Step indicator */}
              <div className="mt-0.5 flex-shrink-0">
                {step.state === 'in-progress' && (
                  <div className="relative flex items-center justify-center">
                    <div className="absolute w-5 h-5 rounded-full bg-primary/20 animate-ping" />
                    <Loader2 className="w-4 h-4 text-primary animate-spin" />
                  </div>
                )}
                {step.state === 'completed' && (
                  <CheckCircle2 className="w-4 h-4 text-secondary" />
                )}
                {step.state === 'error' && (
                  <AlertCircle className="w-4 h-4 text-rose-500" />
                )}
                {step.state === 'pending' && (
                  <div
                    className={`w-4 h-4 rounded-full flex items-center justify-center text-[9px] font-mono ${
                      showNumbers
                        ? 'bg-surface border border-border text-text-muted'
                        : 'bg-transparent border-transparent text-text-muted'
                    }`}
                  >
                    {showNumbers ? idx + 1 : ''}
                  </div>
                )}
              </div>

              {/* Connector line between steps */}
              {!isLast && (
                <div className="hidden mt-2 flex-0 w-0.5 h-4 mx-1 ${
                  step.state === 'completed' ? 'bg-secondary' : 'bg-border/30'
                }" />
              )}

              <div className="flex-1 min-w-0">
                <div className="flex items-center justify-between">
                  <p
                    className={`text-xs font-medium leading-tight ${
                      step.state === 'in-progress'
                        ? 'text-text-primary font-bold'
                        : step.state === 'completed'
                        ? 'text-text-secondary'
                        : 'text-text-muted'
                    }`}
                  >
                    {step.title}
                  </p>
                  {step.state === 'in-progress' && (
                    <span className="text-[9px] text-primary font-mono font-semibold px-1.5 py-0.5 rounded bg-primary/10 border border-primary/20 animate-pulse">
                      Active
                    </span>
                  )}
                </div>
                <p className="text-[10px] text-text-muted mt-0.5 truncate">
                  {step.description}
                </p>
              </div>
            </div>
          );
        })}
      </div>

      {/* Summary when complete */}
      {steps.every((s) => s.state === 'completed') && (
        <div className="mt-2 p-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/20 text-emerald-400 text-xs flex items-center space-x-2">
          <CheckCircle2 className="w-3.5 h-3.5 flex-shrink-0" />
          <span className="font-medium">All steps completed successfully</span>
        </div>
      )}
    </div>
  );
};